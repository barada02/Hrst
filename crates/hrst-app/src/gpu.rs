//! Draws a [`Scene`] on the graphics card, into a picture that egui then shows.
//!
//! Every picture takes two passes: the scene as the sun sees it, to know what
//! lies in shadow, and then the scene as the camera sees it.

use crate::camera::{M4, Pose, V3, sun_view, unit};
use crate::scene::{CORNER, Mesh, Scene};
use eframe::egui::{Color32, TextureId};
use eframe::egui_wgpu::RenderState;
use eframe::wgpu::{self, util::DeviceExt};

/// egui expects this format, holding colours as screens store them.
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Points measured per pixel, for smooth edges.
const SAMPLES: u32 = 4;
/// Must match `SHADOW_SIZE` in the shader.
const SHADOW_SIZE: u32 = 2048;
/// Two matrices and four vectors. Must match `Frame` in the shader.
const FRAME_FLOATS: usize = 2 * 16 + 4 * 4;

/// How to look at the scene.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub pose: Pose,
    /// How far the walls have risen, from 0 to 1.
    pub rise: f32,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub accent: Color32,
}

pub struct Renderer {
    state: RenderState,
    sky: wgpu::RenderPipeline,
    solid: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    frame: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    shadow_map: wgpu::TextureView,
    shadow_group: wgpu::BindGroup,
    loaded: Loaded,
    canvas: Option<(Canvas, TextureId)>,
}

/// The scene on the graphics card.
#[derive(Default)]
struct Loaded {
    solid: Option<Triangles>,
    glass: Option<Triangles>,
    lines: Option<(wgpu::Buffer, u32)>,
    plot: [f32; 2],
}

struct Triangles {
    corners: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

/// The textures a picture is drawn into.
struct Canvas {
    size: [u32; 2],
    fine: wgpu::TextureView,
    depth: wgpu::TextureView,
    picture: wgpu::Texture,
    picture_view: wgpu::TextureView,
}

impl Renderer {
    pub fn new(state: RenderState) -> Renderer {
        let device = &state.device;
        let shader = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));

        let frame = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: (FRAME_FLOATS * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame"),
            layout: &frame_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame.as_entire_binding() }],
        });

        let shadow_use = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
        let shadow_map = view(&texture(device, "shadow", [SHADOW_SIZE; 2], 1, DEPTH, shadow_use));
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let shadow_edge = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let shadow_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow"),
            layout: &shadow_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&shadow_map) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&shadow_edge) },
            ],
        });

        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let (plain, lit) = (layout(&[Some(&frame_layout)]), layout(&[Some(&frame_layout), Some(&shadow_layout)]));

        let corner = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32];
        let corners = wgpu::VertexBufferLayout {
            array_stride: (CORNER * 4) as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &corner,
        };
        let point = wgpu::vertex_attr_array![0 => Float32x3];
        let positions = wgpu::VertexBufferLayout { attributes: &point, ..corners.clone() };
        let ends = wgpu::VertexBufferLayout { array_stride: 12, ..positions.clone() };

        let build = |p: Pipeline| {
            let targets = [Some(wgpu::ColorTargetState {
                format: COLOR,
                blend: p.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(p.vertex),
                layout: Some(p.layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(p.vertex),
                    compilation_options: Default::default(),
                    buffers: p.buffers,
                },
                primitive: wgpu::PrimitiveState { topology: p.topology, cull_mode: p.cull, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(p.writes_depth),
                    depth_compare: Some(p.depth),
                    stencil: Default::default(),
                    bias: p.bias,
                }),
                multisample: wgpu::MultisampleState {
                    count: if p.fragment.is_some() { SAMPLES } else { 1 },
                    ..Default::default()
                },
                fragment: p.fragment.map(|name| wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
        let (with_corners, with_positions, with_ends) = ([Some(corners)], [Some(positions)], [Some(ends)]);
        let surface = Pipeline {
            layout: &lit,
            vertex: "surface_corner",
            fragment: Some("surface_color"),
            buffers: &with_corners,
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull: Some(wgpu::Face::Back),
            depth: wgpu::CompareFunction::Less,
            writes_depth: true,
            bias: Default::default(),
            blend: None,
        };
        let solid = build(surface);
        let glass = build(Pipeline { writes_depth: false, blend, ..surface });
        let lines = build(Pipeline {
            layout: &plain,
            vertex: "line_end",
            fragment: Some("line_color"),
            buffers: &with_ends,
            topology: wgpu::PrimitiveTopology::LineList,
            cull: None,
            writes_depth: false,
            blend,
            ..surface
        });
        let sky = build(Pipeline {
            layout: &plain,
            vertex: "sky_corner",
            fragment: Some("sky_color"),
            buffers: &[],
            cull: None,
            depth: wgpu::CompareFunction::Always,
            writes_depth: false,
            ..surface
        });
        let shadow = build(Pipeline {
            layout: &plain,
            vertex: "shadow_corner",
            fragment: None,
            buffers: &with_positions,
            cull: None,
            bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
            ..surface
        });

        Renderer {
            sky,
            solid,
            glass,
            lines,
            shadow,
            frame,
            frame_group,
            shadow_map,
            shadow_group,
            loaded: Loaded::default(),
            canvas: None,
            state,
        }
    }

    /// The largest side a picture can have.
    pub fn largest(&self) -> u32 {
        self.state.device.limits().max_texture_dimension_2d.min(8192)
    }

    /// Puts a scene on the graphics card, in place of the one before.
    pub fn load(&mut self, scene: &Scene) {
        let device = &self.state.device;
        let buffer = |label: &str, bytes: &[u8], usage: wgpu::BufferUsages| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: bytes, usage })
        };
        let triangles = |mesh: &Mesh| {
            (!mesh.indices.is_empty()).then(|| Triangles {
                corners: buffer("corners", bytemuck::cast_slice(&mesh.corners), wgpu::BufferUsages::VERTEX),
                indices: buffer("indices", bytemuck::cast_slice(&mesh.indices), wgpu::BufferUsages::INDEX),
                count: mesh.indices.len() as u32,
            })
        };
        self.loaded = Loaded {
            solid: triangles(&scene.solid),
            glass: triangles(&scene.glass),
            lines: (!scene.lines.is_empty()).then(|| {
                let ends = buffer("lines", bytemuck::cast_slice(&scene.lines), wgpu::BufferUsages::VERTEX);
                (ends, scene.lines.len() as u32 / 3)
            }),
            plot: scene.plot,
        };
    }

    /// Draws the loaded scene and returns the picture for egui to show.
    pub fn draw(&mut self, size: [u32; 2], look: &Look) -> TextureId {
        let size = size.map(|v| v.clamp(1, self.largest()));
        let (canvas, id) = match self.canvas.take() {
            Some((canvas, id)) if canvas.size == size => (canvas, id),
            old => {
                let canvas = Canvas::new(&self.state.device, size);
                let mut egui = self.state.renderer.write();
                let smooth = wgpu::FilterMode::Linear;
                let id = match old {
                    Some((_, id)) => {
                        egui.update_egui_texture_from_wgpu_texture(
                            &self.state.device,
                            &canvas.picture_view,
                            smooth,
                            id,
                        );
                        id
                    }
                    None => egui.register_native_texture(&self.state.device, &canvas.picture_view, smooth),
                };
                (canvas, id)
            }
        };
        self.paint(&canvas, look);
        self.canvas = Some((canvas, id));
        id
    }

    /// Draws the loaded scene at any size and returns its pixels, as RGBA.
    pub fn pixels(&self, size: [u32; 2], look: &Look) -> Result<Vec<u8>, String> {
        let size = size.map(|v| v.clamp(1, self.largest()));
        let canvas = Canvas::new(&self.state.device, size);
        self.paint(&canvas, look);

        // Rows have to start at multiples of 256 bytes.
        let row = size[0] * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let device = &self.state.device;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pixels"),
            size: padded as u64 * size[1] as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut commands = device.create_command_encoder(&Default::default());
        commands.copy_texture_to_buffer(
            canvas.picture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            extent(size),
        );
        self.state.queue.submit(Some(commands.finish()));

        let (tell, told) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = tell.send(result);
        });
        let failed = |e: String| format!("reading the picture back failed: {e}");
        device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| failed(e.to_string()))?;
        told.recv().map_err(|e| failed(e.to_string()))?.map_err(|e| failed(e.to_string()))?;
        let mapped = buffer.slice(..).get_mapped_range().map_err(|e| failed(e.to_string()))?;
        Ok(mapped.chunks_exact(padded as usize).flat_map(|line| &line[..row as usize]).copied().collect())
    }

    fn paint(&self, canvas: &Canvas, look: &Look) {
        let to_sun = unit([0.48, 0.80, 0.36]);
        let radius = self.loaded.plot[0].hypot(self.loaded.plot[1]) / 2.0 + 3.0;
        let aspect = canvas.size[0] as f32 / canvas.size[1] as f32;
        let frame = frame_data(look, look.pose.matrix(aspect), sun_view(to_sun, radius), to_sun);
        self.state.queue.write_buffer(&self.frame, 0, bytemuck::cast_slice(&frame));

        let mut commands = self.state.device.create_command_encoder(&Default::default());
        let depth = |view, keep: bool| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: if keep { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
            }),
            stencil_ops: None,
        };
        {
            let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                depth_stencil_attachment: Some(depth(&self.shadow_map, true)),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.set_pipeline(&self.shadow);
            draw_triangles(&mut pass, &self.loaded.solid);
        }
        {
            let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("house"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &canvas.fine,
                    depth_slice: None,
                    resolve_target: Some(&canvas.picture_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(depth(&canvas.depth, false)),
                ..Default::default()
            });
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.set_bind_group(1, &self.shadow_group, &[]);
            pass.set_pipeline(&self.sky);
            pass.draw(0..3, 0..1);
            pass.set_pipeline(&self.solid);
            draw_triangles(&mut pass, &self.loaded.solid);
            if let Some((ends, count)) = &self.loaded.lines {
                pass.set_pipeline(&self.lines);
                pass.set_vertex_buffer(0, ends.slice(..));
                pass.draw(0..*count, 0..1);
            }
            pass.set_pipeline(&self.glass);
            draw_triangles(&mut pass, &self.loaded.glass);
        }
        self.state.queue.submit(Some(commands.finish()));
    }
}

/// What differs between the pipelines.
#[derive(Clone, Copy)]
struct Pipeline<'a> {
    layout: &'a wgpu::PipelineLayout,
    vertex: &'a str,
    /// Without one, only depth is drawn.
    fragment: Option<&'a str>,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    topology: wgpu::PrimitiveTopology,
    cull: Option<wgpu::Face>,
    depth: wgpu::CompareFunction,
    writes_depth: bool,
    bias: wgpu::DepthBiasState,
    blend: Option<wgpu::BlendState>,
}

fn draw_triangles(pass: &mut wgpu::RenderPass, triangles: &Option<Triangles>) {
    if let Some(t) = triangles {
        pass.set_vertex_buffer(0, t.corners.slice(..));
        pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..t.count, 0, 0..1);
    }
}

/// The contents of `Frame` in the shader, in the same order.
fn frame_data(look: &Look, camera: M4, sun_camera: M4, to_sun: V3) -> Vec<f32> {
    let [x, y, z] = look.pose.eye();
    let [sx, sy, sz] = to_sun;
    let number = |room: Option<usize>| room.map_or(-1.0, |i| i as f32);
    // Colours are mixed in linear light, like everything in the shader.
    let [r, g, b, _] = look.accent.to_array().map(|v| (v as f32 / 255.0).powf(2.2));
    let mut out: Vec<f32> = camera.into_iter().chain(sun_camera).flatten().collect();
    out.extend([x, y, z, look.rise.max(0.001)]);
    out.extend([sx, sy, sz, 0.0]);
    out.extend([number(look.selected), number(look.hovered), 0.0, 0.0]);
    out.extend([r, g, b, 1.0]);
    out
}

impl Canvas {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Canvas {
        let draw = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let shown = draw | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let picture = texture(device, "picture", size, 1, COLOR, shown);
        Canvas {
            size,
            fine: view(&texture(device, "fine", size, SAMPLES, COLOR, draw)),
            depth: view(&texture(device, "depth", size, SAMPLES, DEPTH, draw)),
            picture_view: view(&picture),
            picture,
        }
    }
}

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers: 1 }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    size: [u32; 2],
    samples: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: extent(size),
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&Default::default())
}

/// Picks the graphics card. A house is light work, so the frugal one that
/// also drives the screen comes first, then the most dependable driver.
/// `WGPU_ADAPTER_NAME` can ask for another one, by a part of its name.
pub fn choose_adapter(
    adapters: &[wgpu::Adapter],
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let wanted = std::env::var("WGPU_ADAPTER_NAME").unwrap_or_default().to_lowercase();
    let rank = |a: &wgpu::Adapter| {
        let info = a.get_info();
        let kind = match info.device_type {
            wgpu::DeviceType::IntegratedGpu => 0,
            wgpu::DeviceType::DiscreteGpu => 1,
            wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => 2,
            wgpu::DeviceType::Cpu => 3,
        };
        let driver = match info.backend {
            wgpu::Backend::Dx12 | wgpu::Backend::Metal => 0,
            wgpu::Backend::Vulkan => 1,
            _ => 2,
        };
        let other = !info.name.to_lowercase().contains(&wanted);
        // An old way of driving a good card is worse than a modern way of driving a lesser one.
        (other, driver == 2, kind, driver)
    };
    adapters
        .iter()
        .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
        .min_by_key(|a| rank(a))
        .cloned()
        .ok_or("no graphics card can draw this window".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_matches_the_shader() {
        let pose = Pose { target: [0.0; 3], yaw: 0.0, pitch: 0.5, distance: 10.0 };
        let look = Look { pose, rise: 1.0, selected: Some(3), hovered: None, accent: Color32::WHITE };
        let data = frame_data(&look, [[1.0; 4]; 4], [[2.0; 4]; 4], [0.0, 1.0, 0.0]);
        assert_eq!(data.len(), FRAME_FLOATS);
        assert_eq!((data[0], data[16], data[35]), (1.0, 2.0, 1.0));
        assert_eq!(data[36..44], [0.0, 1.0, 0.0, 0.0, 3.0, -1.0, 0.0, 0.0]);
    }
}
