use super::state::{EDITOR_CAPACITY, EDITOR_PATH_CAPACITY, EditorInputMode, Navigation, Page};
use super::{commands::resolve_path, files::report_filesystem_service_error, serial};
use crate::keyboard;
use os_kernel::document::DocumentAction;
use os_kernel::graphics::{self, Canvas, Color, DocumentLayout, Rect};

const TEXT_TOP: usize = 76;
const LINE_HEIGHT: usize = 16;
const EDITOR_BACKGROUND: Color = Color::rgb(10, 15, 20);
const TOOLBAR_BACKGROUND: Color = Color::rgb(22, 29, 39);
const CARET_COLOR: Color = Color::rgb(111, 157, 255);

pub(super) fn begin_new(navigation: &mut Navigation) {
    navigation.editor_buffer.fill(0);
    navigation.editor_length = 0;
    navigation.editor_cursor = 0;
    navigation.editor_path.fill(0);
    navigation.editor_path_length = 0;
    navigation.editor_path_input.fill(0);
    navigation.editor_path_input_length = 0;
    navigation.editor_input_mode = EditorInputMode::None;
    navigation.editor_dirty = false;
    navigation.editor_status = "New document";
}

pub(super) fn open_app(navigation: &mut Navigation, path: Option<&str>) {
    let task = DocumentAction::Editor;
    let already_open =
        Navigation::task_bit(task).is_some_and(|bit| navigation.task_mask & bit != 0);
    navigation.raise_task(task);
    if let Some(path) = path {
        open_file(navigation, path);
    } else if !already_open {
        begin_new(navigation);
    }
    navigation.page = Page::Editor;
}

pub(super) fn open_file(navigation: &mut Navigation, path: &str) {
    let mut resolved = [0; EDITOR_PATH_CAPACITY + 1];
    match resolve_path("", path, &mut resolved) {
        Ok(path) if !path.is_empty() => {
            let mut txt_path = [0; EDITOR_PATH_CAPACITY + 1];
            match ensure_txt_extension(path, &mut txt_path) {
                Some(path) => load_path(navigation, path),
                None => {
                    navigation.editor_status = "Text editor only opens .TXT files.";
                    serial::write_str("Editor: only .TXT files can be opened\r\n");
                }
            }
        }
        _ => {
            navigation.editor_status = "Invalid FAT16 path.";
            serial::write_str("Editor: invalid FAT16 path\r\n");
        }
    }
}

pub(super) fn handle_action(navigation: &mut Navigation, action: DocumentAction) {
    match action {
        DocumentAction::EditorNew => begin_new(navigation),
        DocumentAction::EditorOpen => request_path(navigation, EditorInputMode::OpenPath),
        DocumentAction::EditorSave => save(navigation),
        _ => {}
    }
}

pub(super) fn handle_key(
    navigation: &mut Navigation,
    key: keyboard::Key,
    shifted: bool,
    control_down: bool,
) -> bool {
    if navigation.editor_input_mode != EditorInputMode::None {
        return handle_path_key(navigation, key, shifted);
    }

    if control_down && matches!(key, keyboard::Key::Character(b's' | b'S')) {
        save(navigation);
        return true;
    }

    match key {
        keyboard::Key::Character(byte) => insert_byte(navigation, shifted_byte(byte, shifted)),
        keyboard::Key::Enter => insert_byte(navigation, b'\n'),
        keyboard::Key::Backspace => delete_before_cursor(navigation),
        keyboard::Key::ArrowLeft => {
            navigation.editor_cursor = navigation.editor_cursor.saturating_sub(1);
        }
        keyboard::Key::ArrowRight => {
            navigation.editor_cursor = (navigation.editor_cursor + 1).min(navigation.editor_length);
        }
        keyboard::Key::ArrowUp => move_vertical(navigation, false),
        keyboard::Key::ArrowDown => move_vertical(navigation, true),
        keyboard::Key::Tab => {
            for _ in 0..4 {
                insert_byte(navigation, b' ');
            }
        }
        keyboard::Key::Escape => return false,
        _ => return false,
    }
    true
}

pub(super) fn set_cursor_from_pointer(
    navigation: &mut Navigation,
    x: usize,
    y: usize,
    screen_width: usize,
    screen_height: usize,
) {
    let bounds = navigation.window_bounds(DocumentAction::Editor, screen_width, screen_height);
    let local_x = x.saturating_sub(bounds.x.saturating_add(1));
    let local_y = y.saturating_sub(bounds.y.saturating_add(38));
    if local_y < TEXT_TOP {
        return;
    }

    let visible_rows = bounds.height.saturating_sub(38 + TEXT_TOP) / LINE_HEIGHT;
    let columns = bounds.width.saturating_sub(20) / 8;
    let (cursor_line, cursor_column) = cursor_position(navigation);
    let first_line = cursor_line.saturating_sub(visible_rows.saturating_sub(1));
    let first_column = cursor_column.saturating_sub(columns.saturating_sub(1));
    let target_line = first_line + local_y.saturating_sub(TEXT_TOP) / LINE_HEIGHT;
    let line_start = line_start(navigation, target_line);
    let line_end = line_end(navigation, line_start);
    let target_column = first_column + local_x.saturating_sub(8) / 8;
    navigation.editor_cursor = line_start + target_column.min(line_end - line_start);
}

pub(super) fn render(
    canvas: &mut impl Canvas,
    navigation: &Navigation,
    focused_link: Option<usize>,
    bounds: Rect,
) -> DocumentLayout {
    graphics::render_window_custom_at(canvas, "Text editor", focused_link, bounds, |view| {
        let width = view.width();
        let height = view.height();
        let mut layout = DocumentLayout::default();
        if width == 0 || height <= TEXT_TOP {
            return layout;
        }

        view.fill_rect(0, 0, width, height, EDITOR_BACKGROUND);
        view.fill_rect(0, 0, width, 34, TOOLBAR_BACKGROUND);
        view.fill_rect(0, 34, width, 1, Color::rgb(46, 56, 70));
        draw_button(
            view,
            &mut layout,
            focused_link,
            8,
            4,
            54,
            "New",
            DocumentAction::EditorNew,
        );
        draw_button(
            view,
            &mut layout,
            focused_link,
            68,
            4,
            58,
            "Open",
            DocumentAction::EditorOpen,
        );
        draw_button(
            view,
            &mut layout,
            focused_link,
            132,
            4,
            58,
            "Save",
            DocumentAction::EditorSave,
        );

        let right = width.saturating_sub(8);
        let path_caption = match navigation.editor_input_mode {
            EditorInputMode::OpenPath => "Open path:",
            EditorInputMode::SavePath => "Save as:",
            EditorInputMode::None if navigation.editor_path_length == 0 => "Untitled",
            EditorInputMode::None => "File:",
        };
        graphics::draw_text(view, 8, 42, path_caption, graphics::MUTED, 1, right);
        let path_x = 8 + path_caption.len() * 8 + 4;
        let path = if navigation.editor_input_mode == EditorInputMode::None {
            &navigation.editor_path[..navigation.editor_path_length]
        } else {
            &navigation.editor_path_input[..navigation.editor_path_input_length]
        };
        if let Ok(path) = core::str::from_utf8(path) {
            graphics::draw_text(view, path_x, 42, path, graphics::TEXT, 1, right);
        }
        let status_color = if navigation.editor_dirty {
            graphics::ACCENT
        } else {
            graphics::MUTED
        };
        graphics::draw_text(
            view,
            8,
            58,
            navigation.editor_status,
            status_color,
            1,
            right,
        );

        let text_height = height.saturating_sub(TEXT_TOP);
        view.fill_rect(0, TEXT_TOP, width, text_height, EDITOR_BACKGROUND);
        let text_link = layout.link_count();
        layout.add_link(
            DocumentAction::EditorTextArea,
            0,
            TEXT_TOP,
            width,
            text_height,
        );
        if focused_link == Some(text_link) {
            view.fill_rect(0, TEXT_TOP, 2, text_height, CARET_COLOR);
        }

        let (caret_line, caret_column) = cursor_position(navigation);
        let visible_rows = text_height / LINE_HEIGHT;
        let first_line = caret_line.saturating_sub(visible_rows.saturating_sub(1));
        let columns = width.saturating_sub(20) / 8;
        let first_column = caret_column.saturating_sub(columns.saturating_sub(1));
        let mut start = line_start(navigation, first_line);
        for row in 0..visible_rows {
            if start > navigation.editor_length {
                break;
            }
            let end = line_end(navigation, start);
            let line = &navigation.editor_buffer[start..end];
            let visible = line.get(first_column..).unwrap_or_default();
            if let Ok(text) = core::str::from_utf8(visible) {
                graphics::draw_text(
                    view,
                    8,
                    TEXT_TOP + row * LINE_HEIGHT,
                    text,
                    graphics::TEXT,
                    1,
                    right,
                );
            }
            if row + first_line == caret_line {
                let caret_x = 8 + caret_column.saturating_sub(first_column) * 8;
                let caret_y = TEXT_TOP + row * LINE_HEIGHT;
                if caret_x < width.saturating_sub(4) {
                    view.fill_rect(caret_x, caret_y, 1, 13, CARET_COLOR);
                }
            }
            if end >= navigation.editor_length {
                if row + first_line == caret_line && caret_column == end - start {
                    let caret_x = 8 + caret_column.saturating_sub(first_column) * 8;
                    view.fill_rect(caret_x, TEXT_TOP + row * LINE_HEIGHT, 1, 13, CARET_COLOR);
                }
                break;
            }
            start = end + 1;
        }
        layout
    })
}

fn draw_button(
    canvas: &mut impl Canvas,
    layout: &mut DocumentLayout,
    focused_link: Option<usize>,
    x: usize,
    y: usize,
    width: usize,
    label: &str,
    action: DocumentAction,
) {
    let index = layout.link_count();
    let background = if focused_link == Some(index) {
        Color::rgb(45, 63, 84)
    } else {
        Color::rgb(30, 39, 51)
    };
    view_button(canvas, x, y, width, background, label);
    layout.add_link(action, x, y, width, 26);
}

fn view_button(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    width: usize,
    background: Color,
    label: &str,
) {
    graphics::fill_rounded_rect(canvas, x, y, width, 26, 4, background, u8::MAX);
    graphics::draw_text(
        canvas,
        x + 7,
        y + 6,
        label,
        graphics::TEXT,
        1,
        x + width.saturating_sub(4),
    );
}

fn request_path(navigation: &mut Navigation, mode: EditorInputMode) {
    navigation.editor_path_input.fill(0);
    navigation.editor_path_input_length = 0;
    navigation.editor_input_mode = mode;
    navigation.editor_status = match mode {
        EditorInputMode::OpenPath => "Type a FAT16 path, then press Enter.",
        EditorInputMode::SavePath => "Type a FAT16 path, then press Enter.",
        EditorInputMode::None => "Ready",
    };
}

fn handle_path_key(navigation: &mut Navigation, key: keyboard::Key, shifted: bool) -> bool {
    match key {
        keyboard::Key::Character(byte) => {
            let byte = shifted_byte(byte, shifted);
            if navigation.editor_path_input_length < EDITOR_PATH_CAPACITY
                && (byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'/'))
            {
                navigation.editor_path_input[navigation.editor_path_input_length] = byte;
                navigation.editor_path_input_length += 1;
            }
        }
        keyboard::Key::Backspace => {
            navigation.editor_path_input_length =
                navigation.editor_path_input_length.saturating_sub(1);
        }
        keyboard::Key::Enter => submit_path(navigation),
        keyboard::Key::Escape => {
            navigation.editor_input_mode = EditorInputMode::None;
            navigation.editor_path_input_length = 0;
            navigation.editor_status = "Canceled";
        }
        _ => {}
    }
    true
}

fn submit_path(navigation: &mut Navigation) {
    if navigation.editor_path_input_length == 0 {
        navigation.editor_status = "Enter a file path.";
        return;
    }
    let input =
        core::str::from_utf8(&navigation.editor_path_input[..navigation.editor_path_input_length])
            .unwrap_or("");
    let mut path = [0; EDITOR_PATH_CAPACITY + 1];
    let path = match resolve_path("", input, &mut path) {
        Ok(path) if !path.is_empty() => path,
        _ => {
            navigation.editor_status = "Invalid FAT16 path.";
            return;
        }
    };
    let mode = navigation.editor_input_mode;
    let mut txt_path = [0; EDITOR_PATH_CAPACITY + 1];
    let path = match ensure_txt_extension(path, &mut txt_path) {
        Some(path) => path,
        None => {
            navigation.editor_status = "Use a .TXT file name.";
            return;
        }
    };
    navigation.editor_input_mode = EditorInputMode::None;
    match mode {
        EditorInputMode::OpenPath => load_path(navigation, path),
        EditorInputMode::SavePath => {
            navigation.editor_path.fill(0);
            navigation.editor_path[..path.len()].copy_from_slice(path.as_bytes());
            navigation.editor_path_length = path.len();
            save(navigation);
        }
        EditorInputMode::None => {}
    }
}

fn load_path(navigation: &mut Navigation, path: &str) {
    if !has_txt_extension(path) {
        navigation.editor_status = "Text editor only opens .TXT files.";
        serial::write_str("Editor: only .TXT files can be opened\r\n");
        return;
    }

    let mut contents = [0; EDITOR_CAPACITY];
    match crate::fs_service::read_file(path, &mut contents) {
        Ok(length) => {
            let mut normalized = [0; EDITOR_CAPACITY];
            let Some(normalized_length) = normalize_text(&contents[..length], &mut normalized)
            else {
                navigation.editor_status = "File is not supported plain text.";
                serial::write_str("Editor: file is not supported plain text\r\n");
                return;
            };
            navigation.editor_buffer = normalized;
            navigation.editor_length = normalized_length;
            navigation.editor_cursor = 0;
            navigation.editor_path.fill(0);
            navigation.editor_path[..path.len()].copy_from_slice(path.as_bytes());
            navigation.editor_path_length = path.len();
            navigation.editor_dirty = false;
            navigation.editor_status = "File opened";
            serial::write_str("Editor: opened ");
            serial::write_str(path);
            serial::write_str("\r\n");
        }
        Err(error) => {
            navigation.editor_status = "Open failed; see shell output.";
            report_filesystem_service_error(error);
        }
    }
}

fn normalize_text(input: &[u8], output: &mut [u8; EDITOR_CAPACITY]) -> Option<usize> {
    let mut length = 0;
    let mut index = 0;
    while index < input.len() {
        let byte = input[index];
        if byte == b'\r' {
            if input.get(index + 1) == Some(&b'\n') {
                index += 1;
            }
            output[length] = b'\n';
        } else if byte == b'\n' || byte == b'\t' || (0x20..=0x7e).contains(&byte) {
            output[length] = byte;
        } else {
            return None;
        }
        length += 1;
        index += 1;
    }
    Some(length)
}

fn save(navigation: &mut Navigation) {
    if navigation.editor_path_length == 0 {
        request_path(navigation, EditorInputMode::SavePath);
        return;
    }
    let path = core::str::from_utf8(&navigation.editor_path[..navigation.editor_path_length])
        .unwrap_or("");
    if !has_txt_extension(path) {
        navigation.editor_status = "Text editor only saves .TXT files.";
        serial::write_str("Editor: only .TXT files can be saved\r\n");
        return;
    }
    match crate::fs_service::write_file(path, &navigation.editor_buffer[..navigation.editor_length])
    {
        Ok(()) => {
            navigation.editor_dirty = false;
            navigation.editor_status = "Saved";
            serial::write_str("Editor: saved ");
            serial::write_str(path);
            serial::write_str("\r\n");
        }
        Err(error) => {
            navigation.editor_status = "Save failed; see shell output.";
            report_filesystem_service_error(error);
        }
    }
}

fn insert_byte(navigation: &mut Navigation, byte: u8) {
    if navigation.editor_length == EDITOR_CAPACITY {
        navigation.editor_status = "Document limit reached (4 KiB).";
        return;
    }
    navigation.editor_buffer.copy_within(
        navigation.editor_cursor..navigation.editor_length,
        navigation.editor_cursor + 1,
    );
    navigation.editor_buffer[navigation.editor_cursor] = byte;
    navigation.editor_cursor += 1;
    navigation.editor_length += 1;
    navigation.editor_dirty = true;
    navigation.editor_status = "Modified";
}

fn delete_before_cursor(navigation: &mut Navigation) {
    if navigation.editor_cursor == 0 {
        return;
    }
    navigation.editor_buffer.copy_within(
        navigation.editor_cursor..navigation.editor_length,
        navigation.editor_cursor - 1,
    );
    navigation.editor_cursor -= 1;
    navigation.editor_length -= 1;
    navigation.editor_dirty = true;
    navigation.editor_status = "Modified";
}

fn move_vertical(navigation: &mut Navigation, down: bool) {
    let (line, column) = cursor_position(navigation);
    let target_line = if down {
        line + 1
    } else {
        line.saturating_sub(1)
    };
    let start = line_start(navigation, target_line);
    let end = line_end(navigation, start);
    navigation.editor_cursor = start + column.min(end - start);
}

fn cursor_position(navigation: &Navigation) -> (usize, usize) {
    let before_cursor = &navigation.editor_buffer[..navigation.editor_cursor];
    let line = before_cursor.iter().filter(|byte| **byte == b'\n').count();
    let column = before_cursor
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(before_cursor.len(), |index| before_cursor.len() - index - 1);
    (line, column)
}

fn line_start(navigation: &Navigation, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    let mut current_line = 0;
    for (index, byte) in navigation.editor_buffer[..navigation.editor_length]
        .iter()
        .enumerate()
    {
        if *byte == b'\n' {
            current_line += 1;
            if current_line == line {
                return index + 1;
            }
        }
    }
    navigation.editor_length
}

fn line_end(navigation: &Navigation, start: usize) -> usize {
    navigation.editor_buffer[start..navigation.editor_length]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(navigation.editor_length, |offset| start + offset)
}

fn shifted_byte(byte: u8, shifted: bool) -> u8 {
    if shifted && byte.is_ascii_lowercase() {
        byte.to_ascii_uppercase()
    } else {
        byte
    }
}

fn ensure_txt_extension<'a>(
    path: &str,
    output: &'a mut [u8; EDITOR_PATH_CAPACITY + 1],
) -> Option<&'a str> {
    if path.is_empty() || path.len() > EDITOR_PATH_CAPACITY {
        return None;
    }

    let leaf = path.rsplit('/').next()?;
    let length = if let Some((_, extension)) = leaf.rsplit_once('.') {
        if !extension.eq_ignore_ascii_case("TXT") {
            return None;
        }
        path.len()
    } else {
        let length = path.len().checked_add(4)?;
        if length > EDITOR_PATH_CAPACITY {
            return None;
        }
        output[path.len()..length].copy_from_slice(b".TXT");
        length
    };
    output[..path.len()].copy_from_slice(path.as_bytes());
    output[length] = 0;
    core::str::from_utf8(&output[..length]).ok()
}

fn has_txt_extension(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .and_then(|leaf| leaf.rsplit_once('.'))
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("TXT"))
}

#[cfg(test)]
mod tests {
    use super::{EDITOR_CAPACITY, ensure_txt_extension, handle_key, normalize_text};
    use crate::keyboard::Key;
    use crate::ui::shell::state::Navigation;

    #[test]
    fn normalizes_newlines_and_rejects_binary_content() {
        let mut output = [0; EDITOR_CAPACITY];
        assert_eq!(normalize_text(b"one\r\ntwo\rthree", &mut output), Some(13));
        assert_eq!(&output[..13], b"one\ntwo\nthree");
        assert_eq!(normalize_text(b"text\0data", &mut output), None);
    }

    #[test]
    fn edits_text_and_deletes_before_the_cursor() {
        let mut navigation = Navigation::new();
        for key in [
            Key::Character(b'a'),
            Key::Character(b'b'),
            Key::Enter,
            Key::Character(b'c'),
            Key::ArrowLeft,
            Key::Backspace,
        ] {
            assert!(handle_key(&mut navigation, key, false, false));
        }

        assert_eq!(
            &navigation.editor_buffer[..navigation.editor_length],
            b"abc"
        );
        assert_eq!(navigation.editor_cursor, 2);
        assert!(navigation.editor_dirty);
    }

    #[test]
    fn editor_paths_use_txt_extension_only() {
        let mut output = [0; 65];
        assert_eq!(
            ensure_txt_extension("docs/NOTES", &mut output),
            Some("docs/NOTES.TXT")
        );
        assert_eq!(
            ensure_txt_extension("docs/NOTES.txt", &mut output),
            Some("docs/NOTES.txt")
        );
        assert_eq!(ensure_txt_extension("docs/NOTES.CFG", &mut output), None);
    }
}
