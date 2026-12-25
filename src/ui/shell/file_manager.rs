use super::state::{
    FILE_MANAGER_PAGE_SIZE, FileIconPixels, FileItem, Navigation, Page, PendingFileOperation,
};
use super::{report_filesystem_service_error, serial};

const MAX_ICON_PREVIEW_SIZE: usize = 1024 * 1024;
const MAX_FILE_MANAGER_PATH: usize = os_kernel::fat16::MAX_PATH_LENGTH;

pub(super) fn open(navigation: &mut Navigation) {
    navigation.page = Page::Files;
    navigation.file_manager_disk_view = false;
    navigation.raise_task(os_kernel::document::DocumentAction::Files);
    if let Some(bit) = Navigation::task_bit(os_kernel::document::DocumentAction::Files) {
        navigation.window_maximized_mask |= bit;
    }
    navigation.start_menu_open = false;
    navigation.power_menu_open = false;
    navigation.selected_file = None;
    navigation.last_file_click = None;
    navigation.file_page_offset = 0;
    navigation.file_manager_status = None;
    navigation.preview_icon.clear();
    navigation.preview_icon_valid = false;
    refresh(navigation);
    serial::write_str("Files: /");
    serial::write_str(current_path(navigation));
    serial::write_str(" entries=");
    serial::write_decimal(navigation.file_total_count as u64);
    serial::write_str("\r\n");
}

pub(super) fn refresh(navigation: &mut Navigation) {
    let path = current_path(navigation);
    let mut items = [FileItem::EMPTY; FILE_MANAGER_PAGE_SIZE];
    let mut item_count = 0;
    let mut total_count = 0;
    let offset = navigation.file_page_offset;
    let result = crate::fs_service::list_files(path, |entry| {
        if total_count >= offset && item_count < items.len() {
            items[item_count] = FileItem {
                name: entry.name,
                size: entry.size,
                is_directory: entry.is_directory,
            };
            item_count += 1;
        }
        total_count += 1;
    });
    if let Err(error) = result {
        navigation.file_items = [FileItem::EMPTY; FILE_MANAGER_PAGE_SIZE];
        navigation.file_item_count = 0;
        navigation.file_total_count = 0;
        navigation.file_manager_status = Some("Cannot read this FAT16 directory.");
        report_filesystem_service_error(error);
        return;
    }

    if offset > 0 && offset >= total_count {
        navigation.file_page_offset =
            total_count.saturating_sub(1) / FILE_MANAGER_PAGE_SIZE * FILE_MANAGER_PAGE_SIZE;
        navigation.selected_file = None;
        refresh(navigation);
        return;
    }
    navigation.file_items = items;
    navigation.file_item_count = item_count;
    navigation.file_total_count = total_count;
    navigation.file_icon_pixels.clear();
    if navigation
        .file_icon_pixels
        .try_reserve_exact(item_count)
        .is_err()
    {
        navigation.file_manager_status = Some("Not enough memory to cache ICO thumbnails.");
        serial::write_str("Files: not enough memory to cache ICO thumbnails\r\n");
    } else {
        for item in navigation
            .file_items
            .iter()
            .copied()
            .take(navigation.file_item_count)
        {
            let icon = if !item.is_directory && has_extension(&item.name, b"ICO") {
                load_icon_pixels(navigation, item)
            } else {
                FileIconPixels::EMPTY
            };
            navigation.file_icon_pixels.push(icon);
        }
    }
    match crate::fs_service::disk_usage() {
        Ok((used_bytes, capacity_bytes)) => {
            navigation.disk_used_bytes = used_bytes;
            navigation.disk_capacity_bytes = capacity_bytes;
        }
        Err(error) => {
            navigation.disk_used_bytes = 0;
            navigation.disk_capacity_bytes = 0;
            report_filesystem_service_error(error);
        }
    }
    if navigation
        .selected_file
        .is_some_and(|selected| selected >= item_count)
    {
        navigation.selected_file = None;
    }
}

pub(super) fn current_path(navigation: &Navigation) -> &str {
    core::str::from_utf8(&navigation.file_directory[..navigation.file_directory_length])
        .unwrap_or("")
}

pub(super) fn select_item(navigation: &mut Navigation, index: usize) {
    if index < navigation.file_item_count {
        navigation.selected_file = Some(index);
        navigation.file_manager_status = None;
    }
}

pub(super) fn open_item(navigation: &mut Navigation, index: usize) {
    let Some(item) = navigation.file_items.get(index).copied() else {
        return;
    };
    if index >= navigation.file_item_count {
        return;
    }
    let Some((path, path_length)) = item_path(navigation, item) else {
        navigation.file_manager_status = Some("Path is too long for FAT16.");
        return;
    };
    let Ok(path) = core::str::from_utf8(&path[..path_length]) else {
        navigation.file_manager_status = Some("File name is not valid ASCII.");
        return;
    };

    navigation.selected_file = Some(index);
    navigation.last_file_click = None;
    if item.is_directory {
        navigation.file_directory = path_to_directory(&path);
        navigation.file_directory_length = path_length;
        navigation.file_page_offset = 0;
        navigation.selected_file = None;
        navigation.file_manager_status = None;
        refresh(navigation);
        return;
    }
    if has_extension(&item.name, b"ELF") {
        super::processes::run_user_program_from_fat16(path);
        return;
    }
    if has_extension(&item.name, b"ICO") {
        load_icon_preview(navigation, path);
        return;
    }
    if has_extension(&item.name, b"TXT") {
        super::editor::open_app(navigation, Some(path));
    } else {
        navigation.file_manager_status = Some("Only .TXT files can be opened in the text editor.");
        serial::write_str("Files: only .TXT files can be edited\r\n");
    }
}

pub(super) fn handle_action(
    navigation: &mut Navigation,
    action: os_kernel::document::DocumentAction,
) {
    use os_kernel::document::DocumentAction;

    match action {
        DocumentAction::FileManagerItem(index) => select_item(navigation, usize::from(index)),
        DocumentAction::FileManagerParent => {
            if navigation.file_directory_length != 0 {
                let path = current_path(navigation);
                let parent_length = path.rfind('/').unwrap_or(0);
                navigation.file_directory_length = parent_length;
                navigation.file_directory[parent_length..].fill(0);
                navigation.file_page_offset = 0;
                navigation.selected_file = None;
                navigation.file_manager_status = None;
                refresh(navigation);
            }
        }
        DocumentAction::FileManagerRefresh => {
            navigation.file_manager_status = None;
            refresh(navigation);
        }
        DocumentAction::FileManagerPrevious => {
            navigation.file_page_offset = navigation
                .file_page_offset
                .saturating_sub(FILE_MANAGER_PAGE_SIZE);
            navigation.selected_file = None;
            refresh(navigation);
        }
        DocumentAction::FileManagerNext => {
            if navigation.file_page_offset + FILE_MANAGER_PAGE_SIZE < navigation.file_total_count {
                navigation.file_page_offset += FILE_MANAGER_PAGE_SIZE;
                navigation.selected_file = None;
                refresh(navigation);
            }
        }
        DocumentAction::FileManagerNewFile => begin_operation(
            navigation,
            PendingFileOperation::Create,
            "Enter a new 8.3 file name in the shell.",
        ),
        DocumentAction::FileManagerRename => {
            if selected_regular_file(navigation).is_some() {
                begin_operation(
                    navigation,
                    PendingFileOperation::Rename,
                    "Enter the new 8.3 file name in the shell.",
                );
            } else {
                navigation.file_manager_status = Some("Select a regular file to rename.");
            }
        }
        DocumentAction::FileManagerDelete => {
            if selected_regular_file(navigation).is_some() {
                begin_operation(
                    navigation,
                    PendingFileOperation::Delete,
                    "Type YES in the shell to confirm deletion.",
                );
            } else {
                navigation.file_manager_status = Some("Select a regular file to delete.");
            }
        }
        DocumentAction::FileManagerBack => {
            navigation.page = Page::Files;
            navigation.preview_icon.clear();
            navigation.preview_icon_valid = false;
            navigation.file_manager_status = None;
        }
        DocumentAction::FileManagerThisPc => {
            navigation.file_manager_disk_view = false;
        }
        DocumentAction::FileManagerRoot => {
            navigation.file_manager_disk_view = true;
            navigation.file_directory.fill(0);
            navigation.file_directory_length = 0;
            navigation.file_page_offset = 0;
            navigation.selected_file = None;
            navigation.file_manager_status = None;
            refresh(navigation);
        }
        _ => {}
    }
}

pub(super) fn input_prompt(navigation: &Navigation) -> Option<&'static str> {
    match navigation.pending_file_operation? {
        PendingFileOperation::Create => Some("new file name> "),
        PendingFileOperation::Rename => Some("new file name> "),
        PendingFileOperation::Delete => Some("confirm delete (YES/NO)> "),
    }
}

pub(super) fn complete_pending_operation(navigation: &mut Navigation, input: &str) -> bool {
    let Some(operation) = navigation.pending_file_operation.take() else {
        return false;
    };
    let input = input.trim();
    match operation {
        PendingFileOperation::Create => {
            let Some((path, path_length)) = join_current_path(navigation, input) else {
                navigation.file_manager_status = Some("Use one FAT16 8.3 file name.");
                serial::write_str("Files: invalid name; use the FAT16 8.3 format\r\n");
                return true;
            };
            let Ok(path) = core::str::from_utf8(&path[..path_length]) else {
                navigation.file_manager_status = Some("File name is not valid ASCII.");
                return true;
            };
            match crate::fs_service::create_file(path) {
                Ok(()) => {
                    navigation.file_manager_status = Some("File created.");
                    serial::write_str("Files: file created\r\n");
                    navigation.selected_file = None;
                    refresh(navigation);
                }
                Err(error) => {
                    navigation.file_manager_status =
                        Some("File creation failed; see shell output.");
                    report_filesystem_service_error(error);
                }
            }
        }
        PendingFileOperation::Rename => {
            if input.is_empty() || input.contains('/') || input.contains('\\') {
                navigation.file_manager_status = Some("Use one FAT16 8.3 file name.");
                serial::write_str("Files: invalid name; use the FAT16 8.3 format\r\n");
                return true;
            }
            let Some(item) = selected_regular_file(navigation) else {
                navigation.file_manager_status = Some("Select a regular file to rename.");
                return true;
            };
            let Some((source, source_length)) = item_path(navigation, item) else {
                navigation.file_manager_status = Some("Path is too long for FAT16.");
                return true;
            };
            let Some((destination, destination_length)) = join_current_path(navigation, input)
            else {
                navigation.file_manager_status = Some("Path is too long or invalid.");
                return true;
            };
            let (Ok(source), Ok(destination)) = (
                core::str::from_utf8(&source[..source_length]),
                core::str::from_utf8(&destination[..destination_length]),
            ) else {
                navigation.file_manager_status = Some("File name is not valid ASCII.");
                return true;
            };
            match crate::fs_service::rename_file(source, destination) {
                Ok(()) => {
                    navigation.file_manager_status = Some("File renamed.");
                    serial::write_str("Files: file renamed\r\n");
                    navigation.selected_file = None;
                    refresh(navigation);
                }
                Err(error) => {
                    navigation.file_manager_status = Some("Rename failed; see shell output.");
                    report_filesystem_service_error(error);
                }
            }
        }
        PendingFileOperation::Delete => {
            if !input.eq_ignore_ascii_case("YES") {
                navigation.file_manager_status = Some("Deletion cancelled.");
                serial::write_str("Files: deletion cancelled\r\n");
                return true;
            }
            let Some(item) = selected_regular_file(navigation) else {
                navigation.file_manager_status = Some("Select a regular file to delete.");
                return true;
            };
            let Some((path, path_length)) = item_path(navigation, item) else {
                navigation.file_manager_status = Some("Path is too long for FAT16.");
                return true;
            };
            let Ok(path) = core::str::from_utf8(&path[..path_length]) else {
                navigation.file_manager_status = Some("File name is not valid ASCII.");
                return true;
            };
            match crate::fs_service::delete_file(path) {
                Ok(()) => {
                    navigation.file_manager_status = Some("File deleted.");
                    serial::write_str("Files: file deleted\r\n");
                    navigation.selected_file = None;
                    refresh(navigation);
                }
                Err(error) => {
                    navigation.file_manager_status = Some("Deletion failed; see shell output.");
                    report_filesystem_service_error(error);
                }
            }
        }
    }
    true
}

fn begin_operation(
    navigation: &mut Navigation,
    operation: PendingFileOperation,
    status: &'static str,
) {
    navigation.pending_file_operation = Some(operation);
    navigation.file_manager_status = Some(status);
    navigation.last_file_click = None;
}

fn selected_regular_file(navigation: &Navigation) -> Option<FileItem> {
    let item = navigation.file_items.get(navigation.selected_file?)?;
    if navigation.selected_file? >= navigation.file_item_count || item.is_directory {
        return None;
    }
    Some(*item)
}

fn load_icon_preview(navigation: &mut Navigation, path: &str) {
    let size = match crate::fs_service::file_size(path) {
        Ok(size) => size as usize,
        Err(error) => {
            report_filesystem_service_error(error);
            navigation.file_manager_status = Some("Could not read the selected icon.");
            return;
        }
    };
    if size > MAX_ICON_PREVIEW_SIZE {
        navigation.file_manager_status = Some("ICO preview is limited to 1 MiB.");
        serial::write_str("Files: ICO preview exceeds the 1 MiB limit\r\n");
        return;
    }
    let mut bytes = alloc::vec::Vec::new();
    if bytes.try_reserve_exact(size).is_err() {
        navigation.file_manager_status = Some("Not enough memory to preview this ICO.");
        serial::write_str("Files: not enough memory to preview ICO\r\n");
        return;
    }
    bytes.resize(size, 0);
    match crate::fs_service::read_file(path, &mut bytes) {
        Ok(length) if length == size => {}
        Ok(_) => {
            navigation.file_manager_status = Some("ICO changed while being read.");
            return;
        }
        Err(error) => {
            report_filesystem_service_error(error);
            navigation.file_manager_status = Some("Could not read the selected icon.");
            return;
        }
    }

    navigation.preview_path.fill(0);
    navigation.preview_path[..path.len()].copy_from_slice(path.as_bytes());
    navigation.preview_path_length = path.len();
    navigation.preview_icon_valid = os_kernel::graphics::validate_ico(&bytes, 128).is_ok();
    navigation.preview_icon = bytes;
    navigation.page = Page::IconPreview;
    navigation.file_manager_status = None;
    if !navigation.preview_icon_valid {
        serial::write_str("Files: unsupported or invalid ICO image\r\n");
    }
}

fn load_icon_pixels(navigation: &Navigation, item: FileItem) -> FileIconPixels {
    let Some((path, path_length)) = item_path(navigation, item) else {
        return FileIconPixels::EMPTY;
    };
    let Ok(path) = core::str::from_utf8(&path[..path_length]) else {
        return FileIconPixels::EMPTY;
    };
    let size = match crate::fs_service::file_size(path) {
        Ok(size) if size as usize <= MAX_ICON_PREVIEW_SIZE => size as usize,
        Ok(_) => {
            serial::write_str("Files: ICO exceeds the thumbnail size limit\r\n");
            return FileIconPixels::EMPTY;
        }
        Err(error) => {
            report_filesystem_service_error(error);
            return FileIconPixels::EMPTY;
        }
    };

    let mut bytes = alloc::vec::Vec::new();
    if bytes.try_reserve_exact(size).is_err() {
        serial::write_str("Files: not enough memory to cache ICO thumbnail\r\n");
        return FileIconPixels::EMPTY;
    }
    bytes.resize(size, 0);
    match crate::fs_service::read_file(path, &mut bytes) {
        Ok(length) if length == size => {}
        Ok(_) => {
            serial::write_str("Files: ICO changed while creating its thumbnail\r\n");
            return FileIconPixels::EMPTY;
        }
        Err(error) => {
            report_filesystem_service_error(error);
            return FileIconPixels::EMPTY;
        }
    }

    let mut canvas = IconPixelsCanvas::new();
    if os_kernel::graphics::draw_ico(&mut canvas, 0, 0, 16, &bytes).is_err() {
        serial::write_str("Files: invalid or unsupported ICO; using generic icon\r\n");
        return FileIconPixels::EMPTY;
    }
    FileIconPixels {
        colors: canvas.colors,
        visible: canvas.visible,
        is_valid: true,
    }
}

fn item_path(navigation: &Navigation, item: FileItem) -> Option<([u8; 65], usize)> {
    let name_length = short_name_length(&item.name);
    let mut path = navigation.file_directory;
    let mut length = navigation.file_directory_length;
    if length != 0 {
        *path.get_mut(length)? = b'/';
        length += 1;
    }
    let target = path.get_mut(length..length + name_length)?;
    write_short_name(&item.name, target);
    length += name_length;
    path[length] = 0;
    Some((path, length))
}

fn join_current_path(navigation: &Navigation, name: &str) -> Option<([u8; 65], usize)> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || !name.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return None;
    }
    let mut path = navigation.file_directory;
    let mut length = navigation.file_directory_length;
    if length != 0 {
        *path.get_mut(length)? = b'/';
        length += 1;
    }
    path.get_mut(length..length + name.len())?
        .copy_from_slice(name.as_bytes());
    length += name.len();
    if length > MAX_FILE_MANAGER_PATH {
        return None;
    }
    path[length] = 0;
    Some((path, length))
}

fn path_to_directory(path: &str) -> [u8; 65] {
    let mut directory = [0; 65];
    directory[..path.len()].copy_from_slice(path.as_bytes());
    directory
}

fn short_name_length(name: &[u8; 11]) -> usize {
    let base_length = name[..8].iter().position(|byte| *byte == b' ').unwrap_or(8);
    let extension_length = name[8..].iter().position(|byte| *byte == b' ').unwrap_or(3);
    base_length + usize::from(extension_length != 0) + extension_length
}

pub(super) fn write_short_name(name: &[u8; 11], output: &mut [u8]) -> usize {
    let base_length = name[..8].iter().position(|byte| *byte == b' ').unwrap_or(8);
    let extension_length = name[8..].iter().position(|byte| *byte == b' ').unwrap_or(3);
    output[..base_length].copy_from_slice(&name[..base_length]);
    let mut length = base_length;
    if extension_length != 0 {
        output[length] = b'.';
        length += 1;
        output[length..length + extension_length].copy_from_slice(&name[8..8 + extension_length]);
        length += extension_length;
    }
    length
}

fn has_extension(name: &[u8; 11], extension: &[u8; 3]) -> bool {
    name[8..11].eq_ignore_ascii_case(extension)
}

struct IconPixelsCanvas {
    colors: [os_kernel::graphics::Color; 16 * 16],
    visible: [bool; 16 * 16],
}

impl IconPixelsCanvas {
    fn new() -> Self {
        Self {
            colors: [os_kernel::graphics::Color::rgb(10, 15, 20); 16 * 16],
            visible: [false; 16 * 16],
        }
    }
}

impl os_kernel::graphics::Canvas for IconPixelsCanvas {
    fn width(&self) -> usize {
        16
    }

    fn height(&self) -> usize {
        16
    }

    fn put_pixel(&mut self, x: usize, y: usize, color: os_kernel::graphics::Color) {
        let index = y * 16 + x;
        self.colors[index] = color;
        self.visible[index] = true;
    }

    fn get_pixel(&self, x: usize, y: usize) -> os_kernel::graphics::Color {
        self.colors[y * 16 + x]
    }
}
