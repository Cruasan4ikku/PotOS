use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use fontdue::{Font, FontSettings};

const FONT_PATH: &str = "assets/fonts/IBMPlexMono-Regular.ttf";
const FONT_SIZES: [u8; 3] = [12, 13, 24];

fn main() {
    println!("cargo:rerun-if-changed={FONT_PATH}");

    let font_data = fs::read(FONT_PATH).expect("failed to read embedded UI font");
    let font = Font::from_bytes(font_data, FontSettings::default())
        .expect("failed to parse embedded UI font while building");
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR is not set"));
    let mut generated = String::new();

    writeln!(
        generated,
        "#[derive(Clone, Copy)]\npub struct FontGlyph {{ pub codepoint: u32, pub xmin: i32, pub ymin: i32, pub width: usize, pub height: usize, pub advance_width: f32, pub bitmap_offset: usize }}"
    )
    .expect("failed to generate font metadata");

    let codepoints = supported_codepoints();
    for size in FONT_SIZES {
        let mut bitmap = Vec::new();
        let mut glyphs = Vec::new();

        for codepoint in codepoints.iter().copied() {
            let Some(character) = char::from_u32(codepoint) else {
                continue;
            };
            if !font.has_glyph(character) {
                continue;
            }

            let (metrics, pixels) = font.rasterize(character, f32::from(size));
            let bitmap_offset = bitmap.len();
            bitmap.extend_from_slice(&pixels);
            glyphs.push((
                codepoint,
                metrics.xmin,
                metrics.ymin,
                metrics.width,
                metrics.height,
                metrics.advance_width,
                bitmap_offset,
            ));
        }

        let bitmap_path = out_dir.join(format!("ui-font-{size}.bin"));
        fs::write(&bitmap_path, bitmap).expect("failed to write generated UI font bitmap");

        writeln!(
            generated,
            "pub static FONT_{size}_BITMAP: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/ui-font-{size}.bin\"));"
        )
        .expect("failed to generate font bitmap reference");
        writeln!(
            generated,
            "pub static FONT_{size}_GLYPHS: &[FontGlyph] = &["
        )
        .expect("failed to generate font glyph table");
        for (codepoint, xmin, ymin, width, height, advance_width, bitmap_offset) in glyphs {
            writeln!(
                generated,
                "FontGlyph {{ codepoint: {codepoint}, xmin: {xmin}, ymin: {ymin}, width: {width}, height: {height}, advance_width: f32::from_bits(0x{:08X}), bitmap_offset: {bitmap_offset} }},",
                advance_width.to_bits()
            )
            .expect("failed to generate font glyph entry");
        }
        writeln!(generated, "];").expect("failed to finish font glyph table");
    }

    fs::write(out_dir.join("ui-font-atlas.rs"), generated)
        .expect("failed to write generated UI font atlas");
}

fn supported_codepoints() -> BTreeSet<u32> {
    [
        (0x20..=0x7E),
        (0xA0..=0x024F),
        (0x0370..=0x052F),
        (0x2000..=0x206F),
        (0x20A0..=0x20CF),
        (0x2190..=0x21FF),
        (0x2200..=0x22FF),
        (0x2500..=0x257F),
        (0x2580..=0x25FF),
    ]
    .into_iter()
    .flatten()
    .collect()
}
