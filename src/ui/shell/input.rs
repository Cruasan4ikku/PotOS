use super::*;

pub(super) fn render_input_line(
    display: &mut Option<Console<'_>>,
    input: &[u8],
    cursor: &mut graphics::Cursor,
    visible: bool,
) {
    if let Some(canvas) = display.as_mut() {
        cursor.hide(canvas);
        graphics::render_command_line(canvas, input, visible);
        cursor.show(canvas);
        canvas.present_rect(graphics::Rect::new(
            0,
            canvas.height().saturating_sub(80),
            canvas.width(),
            32,
        ));
        if cursor.bounds().is_some() {
            let (x, y) = cursor.position();
            canvas.draw_pointer_overlay(x, y);
        }
    }
}

pub(super) fn finish_line(buffer: &[u8], too_long: bool) -> Result<&str, InputError> {
    if too_long {
        return Err(InputError::TooLong);
    }

    core::str::from_utf8(buffer).map_err(|_| InputError::InvalidEncoding)
}
