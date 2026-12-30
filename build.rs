use resvg::{tiny_skia, usvg};
use std::{env, fs, path::PathBuf};

const APP: &str = "CooperDesk";
const BIN: &str = env!("CARGO_PKG_NAME");
// Native title bar, taskbar and Explorer sizes, including fractional DPI.
const SIZES: &[u16] = &[16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 256];

fn icon(svg: &[u8]) -> Vec<u8> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).expect("invalid app icon");
    let mut ico = vec![0, 0, 1, 0];
    ico.extend((SIZES.len() as u16).to_le_bytes());
    let mut pixels = Vec::new();
    for &side in SIZES {
        let scale = f32::from(side) / tree.size().width();
        let mut pixmap = tiny_skia::Pixmap::new(side.into(), side.into()).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        let png = pixmap.encode_png().unwrap();
        // ICO encodes 256 as zero. Each entry points past the whole directory.
        let offset = 6 + SIZES.len() * 16 + pixels.len();
        ico.extend([side as u8, side as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        pixels.extend(png);
    }
    ico.extend(pixels);
    ico
}

fn main() {
    println!("cargo:rerun-if-changed=assets/app.svg");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("app.ico"), icon(include_bytes!("assets/app.svg"))).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let numeric = format!(
        "{},{},{},0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    // GPUI loads icon group 1 from the desktop executable.
    let rc = format!(
        r#"
1 ICON "app.ico"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "{APP}\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "InternalName", "{BIN}\0"
      VALUE "OriginalFilename", "{BIN}.exe\0"
      VALUE "ProductName", "{APP}\0"
      VALUE "ProductVersion", "{version}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );
    let script = out.join("app.rc");
    fs::write(&script, rc).unwrap();
    embed_resource::compile_for(script, [BIN], embed_resource::ParamsIncludeDirs([&out]))
        .manifest_required()
        .expect("failed to embed Windows application resources");
}
