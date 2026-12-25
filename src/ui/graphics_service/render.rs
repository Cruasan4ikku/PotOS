use font8x8::{BASIC_FONTS, UnicodeFonts};

use super::Surface;

pub(super) fn fill_surface_rect(
    surface: &mut Surface,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    color: u32,
) {
    let surface_width = surface.width as usize;
    let surface_height = surface.height as usize;
    let x = x as usize;
    let y = y as usize;
    let right = x.saturating_add(width as usize).min(surface_width);
    let bottom = y.saturating_add(height as usize).min(surface_height);
    if x >= right || y >= bottom {
        return;
    }
    for row in y..bottom {
        for column in x..right {
            surface.pixels[row * surface_width + column] = color;
        }
    }
}

pub(super) fn draw_surface_text(
    surface: &mut Surface,
    x: u32,
    y: u32,
    color: u32,
    scale: usize,
    text: &[u8],
) {
    let mut cursor_x = x as usize;
    let cursor_y = y as usize;
    let surface_width = surface.width as usize;
    let surface_height = surface.height as usize;
    for byte in text {
        let character = char::from(*byte);
        let Some(rows) = BASIC_FONTS.get(character).or_else(|| BASIC_FONTS.get('?')) else {
            continue;
        };
        for (row, bits) in rows.iter().enumerate() {
            for column in 0..8 {
                if bits & (1 << column) == 0 {
                    continue;
                }
                let glyph_x = cursor_x.saturating_add(column * scale);
                let glyph_y = cursor_y.saturating_add(row * scale);
                if glyph_x >= surface_width || glyph_y >= surface_height {
                    continue;
                }
                for pixel_y in glyph_y..(glyph_y + scale).min(surface_height) {
                    for pixel_x in glyph_x..(glyph_x + scale).min(surface_width) {
                        surface.pixels[pixel_y * surface_width + pixel_x] = color;
                    }
                }
            }
        }
        cursor_x = cursor_x.saturating_add(8 * scale);
        if cursor_x >= surface_width {
            break;
        }
    }
}
