use crate::Part;
use serde_json::{Value, json};

/// Writes a binary glTF 2.0 file, with one named node per part.
pub fn to_glb(parts: &[Part]) -> Vec<u8> {
    let mut bin: Vec<u8> = vec![];
    let (mut views, mut accessors, mut meshes, mut nodes, mut materials) = (vec![], vec![], vec![], vec![], vec![]);

    for p in parts.iter().filter(|p| !p.indices.is_empty()) {
        let mut view = |bytes: Vec<u8>, target: u32| {
            views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len(), "target": target}));
            bin.extend(bytes);
            views.len() - 1
        };
        let floats = |v: &[[f32; 3]]| v.iter().flatten().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
        let pos = view(floats(&p.positions), 34962);
        let nrm = view(floats(&p.normals), 34962);
        let idx = view(p.indices.iter().flat_map(|i| i.to_le_bytes()).collect(), 34963);

        let limit = |pick: fn(f32, f32) -> f32| -> [f32; 3] {
            p.positions.iter().copied().reduce(|a, b| [0, 1, 2].map(|i| pick(a[i], b[i]))).unwrap()
        };
        let first = accessors.len();
        accessors.push(json!({"bufferView": pos, "componentType": 5126, "count": p.positions.len(),
            "type": "VEC3", "min": limit(f32::min), "max": limit(f32::max)}));
        accessors.push(json!({"bufferView": nrm, "componentType": 5126, "count": p.normals.len(), "type": "VEC3"}));
        accessors.push(json!({"bufferView": idx, "componentType": 5125, "count": p.indices.len(), "type": "SCALAR"}));

        // glTF colours are linear; ours are sRGB.
        let c = p.color;
        let linear = [c[0].powf(2.2), c[1].powf(2.2), c[2].powf(2.2), c[3]];
        let mut material = json!({"name": p.name,
            "pbrMetallicRoughness": {"baseColorFactor": linear, "metallicFactor": 0.0, "roughnessFactor": 0.9}});
        if c[3] < 1.0 {
            material["alphaMode"] = json!("BLEND");
        }
        materials.push(material);
        meshes.push(json!({"name": p.name, "primitives": [{
            "attributes": {"POSITION": first, "NORMAL": first + 1}, "indices": first + 2, "material": meshes.len()}]}));
        nodes.push(json!({"name": p.name, "mesh": nodes.len()}));
    }

    let doc: Value = json!({
        "asset": {"version": "2.0", "generator": "Hrst"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes, "meshes": meshes, "materials": materials,
        "accessors": accessors, "bufferViews": views,
        "buffers": [{"byteLength": bin.len()}],
    });
    let mut text = doc.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');

    let mut out = vec![];
    let total = 12 + 8 + text.len() + 8 + bin.len();
    out.extend(b"glTF");
    out.extend(2u32.to_le_bytes());
    out.extend((total as u32).to_le_bytes());
    for (kind, data) in [(b"JSON", &text), (b"BIN\0", &bin)] {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(kind);
        out.extend(data);
    }
    out
}
