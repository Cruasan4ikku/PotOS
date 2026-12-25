use crate::document::{Document, DocumentAction, Node, NumberFormat};

const MAX_DOCUMENT_LINKS: usize = 64;
const MAX_DOCUMENT_HOVER_REGIONS: usize = 8;
const CURSOR_SAVE_SIDE: usize = 16;
const CURSOR_SAVE_PIXELS: usize = CURSOR_SAVE_SIDE * CURSOR_SAVE_SIDE;

mod canvas;
mod desktop;
mod document;
mod ico;
mod icons;
mod taskbar;
mod text;
mod window;

use canvas::add_link;
pub use canvas::{
    ACCENT, BACKGROUND, BORDER, CODE, Canvas, CanvasView, ClippedCanvas, Color, Cursor,
    DocumentLayout, FILE_ICON_HIGHLIGHT, FILE_ICON_MID, FILE_ICON_SHADOW, LINK, LinkHitbox, MUTED,
    PANEL, Rect, SHADOW, TEXT, fill_rounded_rect,
};
pub use desktop::render_desktop;
pub use document::{render_document, render_document_with_focus};
pub use ico::Error as IconError;
pub use icons::FileIcon;
pub use taskbar::{
    render_taskbar, render_taskbar_with_status, taskbar_menu_damage, taskbar_status_damage,
};
pub use text::draw_text;
use text::{draw_number, draw_text_sized, text_width};
pub use text::{draw_pointer, render_command_line};
pub use window::{
    render_window, render_window_custom, render_window_custom_at, window_bounds, window_bounds_at,
};

pub fn draw_file_icon(canvas: &mut impl Canvas, x: usize, y: usize, size: usize, icon: FileIcon) {
    icons::draw_file_icon(canvas, x, y, size, icon);
}

pub fn draw_ico(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    size: usize,
    bytes: &[u8],
) -> Result<(), IconError> {
    ico::draw(canvas, x, y, size, bytes)
}

pub fn validate_ico(bytes: &[u8], target_size: usize) -> Result<(), IconError> {
    ico::best_frame(bytes, target_size).map(|_| ())
}

#[cfg(test)]
mod tests;
