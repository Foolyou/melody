use resvg::{tiny_skia, usvg};
use std::{fs, path::Path};

fn icons() -> [(&'static str, Vec<u8>); 2] {
    let tree = usvg::Tree::from_str(
        include_str!("../assets/Note.svg"),
        &usvg::Options::default(),
    )
    .unwrap();
    let raster = |size| {
        let mut pixels = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        pixels.encode_png().unwrap()
    };
    let sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut data = Vec::new();
    for side in sizes {
        let png = raster(side);
        let offset = 6 + 16 * sizes.len() + data.len();
        ico.extend([side as u8, side as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        data.extend(png);
    }
    ico.extend(data);
    [
        ("assets/Note.png", raster(1024)),
        ("../../packaging/windows/Melody.ico", ico),
    ]
}

fn main() {
    for (name, bytes) in icons() {
        fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join(name), bytes).unwrap();
    }
}

#[test]
fn launcher_assets_match_shared_artwork() {
    for (name, bytes) in icons() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
        assert!(
            fs::read(file).unwrap() == bytes,
            "Run cargo run -p melody-app --example branding"
        );
    }
}
