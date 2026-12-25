//! Puts the icon and the version into the .exe, for File Explorer to show.

#[path = "src/icon.rs"]
mod icon;

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let folder = std::env::var("OUT_DIR").unwrap();
    let folder = Path::new(&folder);
    std::fs::write(folder.join("hrst.ico"), ico(&[16, 24, 32, 48, 64, 256])).unwrap();

    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.replace('.', ",");
    let resources = format!(
        r#"1 ICON "hrst.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Hrst"
      VALUE "ProductName", "Hrst"
      VALUE "FileVersion", "{version}"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let script = folder.join("hrst.rc");
    std::fs::write(&script, resources).unwrap();
    embed_resource::compile(&script, embed_resource::NONE).manifest_optional().unwrap();
}

/// A Windows icon file with one picture for each size.
fn ico(sizes: &[u32]) -> Vec<u8> {
    let mut index = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut pictures = vec![];
    for &size in sizes {
        let start = 6 + 16 * sizes.len() + pictures.len();
        let before = pictures.len();
        // A bitmap header. The height counts a second, unused mask.
        for v in [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            pictures.extend(v.to_le_bytes());
        }
        let rgba = icon::draw(size);
        for row in rgba.chunks_exact(size as usize * 4).rev() {
            pictures.extend(row.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        }
        let mask = size.div_ceil(32) * 4 * size;
        pictures.resize(pictures.len() + mask as usize, 0);

        // 256 is written as 0.
        index.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        index.extend(((pictures.len() - before) as u32).to_le_bytes());
        index.extend((start as u32).to_le_bytes());
    }
    index.extend(pictures);
    index
}
