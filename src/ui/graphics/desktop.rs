use super::icons::draw_action_icon;
use super::*;

const DESKTOP_TOP: Color = Color::rgb(10, 14, 23);
const DESKTOP_BOTTOM: Color = Color::rgb(22, 30, 43);
const ICON_SURFACE: Color = Color::rgb(35, 44, 58);
const ICON_BORDER: Color = Color::rgb(64, 77, 95);

pub fn render_desktop(canvas: &mut impl Canvas, focused_link: Option<usize>) -> DocumentLayout {
    let mut layout = DocumentLayout::default();
    let width = canvas.width();
    let height = canvas.height();
    if width == 0 || height == 0 {
        return layout;
    }

    render_background(canvas);
    let icon_size = if height >= 500 {
        72
    } else if height >= 300 {
        56
    } else {
        40
    };
    let column_gap = if width >= 640 { 44 } else { 16 };
    let row_pitch = if height >= 500 {
        134
    } else if height >= 300 {
        104
    } else {
        56
    };
    let left = if width >= 640 { 56 } else { 12 };
    let top = if height >= 500 {
        42
    } else if height >= 300 {
        24
    } else {
        8
    };
    let cell_height = icon_size + 30;

    let applications = [
        ("Terminal", DocumentAction::Terminal),
        ("Files", DocumentAction::Files),
        ("Editor", DocumentAction::Editor),
        ("Settings", DocumentAction::Settings),
        ("System", DocumentAction::Memory),
        ("Doom", DocumentAction::Doom),
    ];
    for (index, (label, action)) in applications.iter().enumerate() {
        let column = index % 2;
        let row = index / 2;
        let x = left + column * (icon_size + column_gap);
        let y = top + row * row_pitch;
        let focused = focused_link == Some(index);
        let hitbox_x = x.saturating_sub(6);
        let hitbox_width = icon_size + 20;

        let cell_bounds = Rect::new(
            hitbox_x,
            y.saturating_sub(5),
            hitbox_width,
            cell_height + 10,
        );
        let clip = canvas.clip_bounds();
        let intersects_clip = cell_bounds.x < clip.x.saturating_add(clip.width)
            && clip.x < cell_bounds.x.saturating_add(cell_bounds.width)
            && cell_bounds.y < clip.y.saturating_add(clip.height)
            && clip.y < cell_bounds.y.saturating_add(cell_bounds.height);

        if intersects_clip {
            if focused {
                fill_rounded_rect(
                    canvas,
                    hitbox_x,
                    y.saturating_sub(5),
                    hitbox_width,
                    cell_height + 10,
                    10,
                    Color::rgb(57, 78, 105),
                    100,
                );
            }
            draw_app_icon(canvas, x, y, icon_size, *action);
            let label_width = text_width(label, 1);
            let label_x = x + icon_size.saturating_sub(label_width) / 2;
            draw_text(
                canvas,
                label_x,
                y + icon_size + 10,
                label,
                if focused {
                    Color::rgb(255, 255, 255)
                } else {
                    TEXT
                },
                1,
                x + icon_size + 8,
            );
        }
        add_link(
            &mut layout,
            *action,
            hitbox_x,
            y.saturating_sub(5),
            hitbox_width,
            cell_height + 10,
        );
    }

    layout
}

pub(super) fn draw_app_icon(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    size: usize,
    action: DocumentAction,
) {
    fill_rounded_rect(canvas, x, y, size, size, 12, ICON_SURFACE, u8::MAX);
    fill_rounded_rect(
        canvas,
        x + 1,
        y + 1,
        size.saturating_sub(2),
        size.saturating_sub(2),
        11,
        Color::rgb(28, 36, 49),
        u8::MAX,
    );
    canvas.fill_rect(x + 10, y + 1, size.saturating_sub(20), 1, ICON_BORDER);

    let sprite_size = size.saturating_sub(20);
    let sprite_x = x + (size - sprite_size) / 2;
    let sprite_y = y + (size - sprite_size) / 2;
    draw_action_icon(canvas, sprite_x, sprite_y, sprite_size, action);
}

fn render_background(canvas: &mut impl Canvas) {
    let width = canvas.width();
    let height = canvas.height();
    const BANDS: usize = 12;
    for band in 0..BANDS {
        let start = width * band / BANDS;
        let end = width * (band + 1) / BANDS;
        let blend = band as u16;
        let red = blend_channel(DESKTOP_BOTTOM.red, DESKTOP_TOP.red, blend, 11 - blend);
        let green = blend_channel(DESKTOP_BOTTOM.green, DESKTOP_TOP.green, blend, 11 - blend);
        let blue = blend_channel(DESKTOP_BOTTOM.blue, DESKTOP_TOP.blue, blend, 11 - blend);
        canvas.fill_rect(
            start,
            0,
            end.saturating_sub(start),
            height,
            Color::rgb(red, green, blue),
        );
    }
    canvas.fill_rect(
        0,
        height.saturating_sub(2),
        width,
        2,
        Color::rgb(31, 41, 56),
    );
}

fn blend_channel(foreground: u8, background: u8, weight: u16, inverse: u16) -> u8 {
    ((u16::from(foreground) * weight + u16::from(background) * inverse) / 11) as u8
}
