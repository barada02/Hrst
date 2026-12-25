//! Hrst: describe a house in your own words, watch it being designed, and look
//! at it in 3D.
//!
//! One window with the conversation on the left and the house on the right.
//! [`app`] holds it together. The AI and the solver work on other threads (see
//! [`worker`]), so the window never freezes.

// Without this, Windows opens a terminal next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod camera;
mod chat;
mod details;
mod gpu;
mod plan_view;
mod project;
mod reveal;
mod scene;
mod settings;
mod theme;
mod view3d;
mod worker;

use app::{App, Start, Tab};
use eframe::egui::{IconData, ViewportBuilder};
use eframe::egui_wgpu::wgpu::Backends;
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

fn main() -> ExitCode {
    note_crashes();
    let start = match read_args(std::env::args().skip(1)) {
        Ok(start) => start,
        Err(e) => return complain(&e),
    };
    let mut setup = WgpuSetupCreateNew {
        native_adapter_selector: Some(Arc::new(gpu::choose_adapter)),
        ..WgpuSetupCreateNew::without_display_handle()
    };
    // Some Intel Vulkan drivers for Windows crash as soon as they are asked
    // about a window, even if another driver is then used. `WGPU_BACKEND` can
    // still ask for Vulkan.
    if cfg!(windows) && Backends::from_env().is_none() {
        setup.instance_descriptor.backends = Backends::DX12 | Backends::GL;
    }
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Hrst")
            .with_inner_size([1340.0, 840.0])
            .with_min_inner_size([940.0, 560.0])
            .with_icon(icon())
            .with_drag_and_drop(true),
        wgpu_options: WgpuConfiguration { wgpu_setup: WgpuSetup::CreateNew(setup), ..Default::default() },
        centered: true,
        ..Default::default()
    };
    match eframe::run_native("Hrst", options, Box::new(|cc| Ok(Box::new(App::new(cc, start)?)))) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => complain(&format!("Hrst could not open its window: {e}")),
    }
}

/// Shows an error when there is no window to show it in.
fn complain(text: &str) -> ExitCode {
    eprintln!("{text}");
    rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title("Hrst").set_description(text).show();
    ExitCode::FAILURE
}

/// Leaves a note after a crash, since there is no terminal to print it to.
fn note_crashes() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let trace = std::backtrace::Backtrace::force_capture();
        let note = format!("{info}\n\n{trace}\n");
        let _ = project::write(&project::data_folder().join("crash.txt"), note.as_bytes());
        usual(info);
    }));
}

/// The command line can name a file to open. The options are for trying out
/// the window without hands:
///
/// * `--example` makes the example house, `--say TEXT` sends a message
/// * `--view 3d|plan|settings` and `--select ROOM` choose what to look at
/// * `--shot FILE` saves a picture of the window once it has settled, or after
///   `--after SECONDS`, and closes it
fn read_args(mut args: impl Iterator<Item = String>) -> Result<Start, String> {
    let path = |text: String| std::path::absolute(&text).unwrap_or(PathBuf::from(text));
    let mut start = Start::default();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--example" => start.example = true,
            "--say" => start.say = Some(value()?),
            "--select" => start.select = Some(value()?),
            "--shot" => start.shot = Some(path(value()?)),
            "--after" => start.after = Some(value()?.parse().map_err(|_| "--after needs a number of seconds")?),
            "--view" => {
                start.tab = Some(match value()?.as_str() {
                    "3d" => Tab::View,
                    "plan" => Tab::Plan,
                    "settings" => Tab::Settings,
                    other => return Err(format!("there is no view called {other}")),
                })
            }
            _ if arg.starts_with("--") => return Err(format!("there is no option called {arg}")),
            _ => start.open = Some(path(arg)),
        }
    }
    Ok(start)
}

/// A white house on a tile of fired clay.
fn icon() -> IconData {
    const SIZE: u32 = 64;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for i in 0..SIZE * SIZE {
        // From -1 to 1 across the tile, y pointing down.
        let at = |v: u32| (v as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
        let (x, y) = (at(i % SIZE).abs(), at(i / SIZE));
        let tile = (x - 0.62).max(0.0).hypot((y.abs() - 0.62).max(0.0)) < 0.34;
        let roof = y < -0.02 && x < (y + 0.62) * 1.1;
        let body = (-0.02..0.56).contains(&y) && x < 0.46;
        let door = y > 0.14 && x < 0.13;
        rgba.extend(match (tile, (roof || body) && !door) {
            (false, _) => [0; 4],
            (true, true) => [255, 250, 244, 255],
            (true, false) => [228, 128, 82, 255],
        });
    }
    IconData { rgba, width: SIZE, height: SIZE }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(args: &[&str]) -> Result<Start, String> {
        read_args(args.iter().map(|a| a.to_string()))
    }

    #[test]
    fn reads_the_command_line() {
        let start = read(&["house.hrst", "--view", "plan", "--say", "a b", "--after", "2.5"]).unwrap();
        assert!(start.open.is_some_and(|p| p.is_absolute() && p.ends_with("house.hrst")));
        assert_eq!((start.tab, start.say.as_deref(), start.after), (Some(Tab::Plan), Some("a b"), Some(2.5)));
        assert!(read(&[]).is_ok_and(|s| s.open.is_none() && !s.example));
        for wrong in [&["--nonsense"][..], &["--say"], &["--view", "roof"], &["--after", "soon"]] {
            assert!(read(wrong).is_err());
        }
    }

    #[test]
    fn the_icon_is_complete() {
        let icon = icon();
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
        // Clear corners, a white house.
        let pixel = |x: usize, y: usize| &icon.rgba[(y * 64 + x) * 4..][..4];
        assert_eq!((pixel(0, 0), pixel(24, 40)), (&[0, 0, 0, 0][..], &[255, 250, 244, 255][..]));
    }
}
