use super::*;

include!(concat!(env!("OUT_DIR"), "/ui-font-atlas.rs"));

pub fn render_command_line(canvas: &mut impl Canvas, input: &[u8], visible: bool) {
    if !visible {
        return;
    }
    let width = canvas.width();
    let height = canvas.height();
    if width == 0 || height == 0 {
        return;
    }

    let top = height.saturating_sub(80);
    canvas.fill_rect(0, top, width, 32, PANEL);
    canvas.fill_rect(0, top, width, 1, MUTED);

    let text_y = top.saturating_add(9);
    let input_x = 50;
    let right = width.saturating_sub(8);
    draw_text(canvas, 12, text_y, "os> ", ACCENT, 1, right);

    let available_characters = right.saturating_sub(input_x) / 8;
    let start = input.len().saturating_sub(available_characters);
    if available_characters > 0 {
        draw_ascii(canvas, input_x, text_y, &input[start..], TEXT, 1, right);
    }
}

pub fn draw_pointer(canvas: &mut impl Canvas, x: usize, y: usize) {
    let pointer = Color::rgb(255, 255, 255);
    canvas.fill_rect(x, y, 2, 12, pointer);
    canvas.fill_rect(x.saturating_sub(4), y.saturating_add(4), 10, 2, pointer);
}

pub fn draw_text(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    text: &str,
    color: Color,
    scale: usize,
    right: usize,
) -> usize {
    draw_characters(
        canvas,
        x,
        y,
        text.chars(),
        color,
        12.0 * scale as f32,
        right,
    )
}

pub(super) fn draw_text_sized(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    text: &str,
    color: Color,
    font_size: usize,
    right: usize,
) -> usize {
    draw_characters(canvas, x, y, text.chars(), color, font_size as f32, right)
}

pub(super) fn text_width(text: &str, scale: usize) -> usize {
    if scale == 0 {
        return 0;
    }
    let font_size = 12usize.saturating_mul(scale);
    let glyphs = glyphs_for_size(font_size);
    text.chars().fold(0usize, |width, character| {
        if character == '\n' {
            width
        } else {
            width.saturating_add(round_up(glyph_for(glyphs, character).advance_width))
        }
    })
}

fn draw_ascii(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    bytes: &[u8],
    color: Color,
    scale: usize,
    right: usize,
) -> usize {
    draw_characters(
        canvas,
        x,
        y,
        bytes.iter().map(|byte| *byte as char),
        color,
        12.0 * scale as f32,
        right,
    )
}

fn draw_characters(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    characters: impl Iterator<Item = char>,
    color: Color,
    font_size: f32,
    right: usize,
) -> usize {
    let origin_x = x;
    let font_size = round_up(font_size);
    if font_size == 0 {
        return y;
    }
    let glyphs = glyphs_for_size(font_size);
    let line_height = font_size + 6;
    let mut cursor_x = x;
    let mut cursor_y = y;

    for character in characters {
        if character == '\n' {
            cursor_x = origin_x;
            cursor_y = cursor_y.saturating_add(line_height);
            continue;
        }
        let glyph = glyph_for(glyphs, character);
        let advance = round_up(glyph.advance_width);
        if cursor_x.saturating_add(advance) > right {
            cursor_x = origin_x;
            cursor_y = cursor_y.saturating_add(line_height);
        }
        if cursor_y.saturating_add(line_height) > canvas.height() {
            return cursor_y;
        }

        draw_glyph(canvas, cursor_x, cursor_y, glyphs, glyph, color, font_size);
        cursor_x = cursor_x.saturating_add(advance);
    }

    cursor_y.saturating_add(line_height)
}

fn glyphs_for_size(font_size: usize) -> (&'static [FontGlyph], &'static [u8]) {
    match font_size {
        0..=12 => (FONT_12_GLYPHS, FONT_12_BITMAP),
        13 => (FONT_13_GLYPHS, FONT_13_BITMAP),
        _ => (FONT_24_GLYPHS, FONT_24_BITMAP),
    }
}

fn glyph_for(glyphs: (&'static [FontGlyph], &'static [u8]), character: char) -> &'static FontGlyph {
    let (entries, _) = glyphs;
    let codepoint = character as u32;
    let index = entries
        .binary_search_by_key(&codepoint, |glyph| glyph.codepoint)
        .or_else(|_| entries.binary_search_by_key(&u32::from(b'?'), |glyph| glyph.codepoint))
        .unwrap_or(0);
    &entries[index]
}

fn draw_glyph(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    glyphs: (&'static [FontGlyph], &'static [u8]),
    glyph: &FontGlyph,
    color: Color,
    font_size: usize,
) {
    let (_, bitmap) = glyphs;
    let baseline = y.saturating_add(font_size) as isize;
    let origin_x = x as isize + glyph.xmin as isize;
    let origin_y = baseline - glyph.ymin as isize - glyph.height as isize;
    for row in 0..glyph.height {
        for column in 0..glyph.width {
            let alpha = bitmap[glyph.bitmap_offset + row * glyph.width + column];
            if alpha != 0 {
                let pixel_x = origin_x + column as isize;
                let pixel_y = origin_y + row as isize;
                if pixel_x >= 0 && pixel_y >= 0 {
                    canvas.blend_pixel(pixel_x as usize, pixel_y as usize, color, alpha);
                }
            }
        }
    }
}

fn round_up(value: f32) -> usize {
    let truncated = value as usize;
    truncated + usize::from(value > truncated as f32)
}

pub(super) fn draw_number(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    mut value: u64,
    format: NumberFormat,
    right: usize,
) -> usize {
    match format {
        NumberFormat::Decimal => {
            let mut digits = [0; 20];
            let mut start = digits.len();

            if value == 0 {
                digits[start - 1] = b'0';
                start -= 1;
            } else {
                while value > 0 {
                    start -= 1;
                    digits[start] = b'0' + (value % 10) as u8;
                    value /= 10;
                }
            }

            draw_ascii(canvas, x, y, &digits[start..], ACCENT, 2, right)
        }
        NumberFormat::Hexadecimal => {
            let mut digits = [0; 16];
            for (index, digit) in digits.iter_mut().enumerate() {
                let shift = (15 - index) * 4;
                let value = ((value >> shift) & 0xF) as u8;
                *digit = if value < 10 {
                    b'0' + value
                } else {
                    b'A' + value - 10
                };
            }

            let first = digits.iter().position(|digit| *digit != b'0').unwrap_or(15);
            let prefix_y = draw_text(canvas, x, y, "0x", ACCENT, 2, right);
            draw_ascii(
                canvas,
                x.saturating_add(32),
                y,
                &digits[first..],
                ACCENT,
                2,
                right,
            )
            .max(prefix_y)
        }
    }
}
