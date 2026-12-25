use alloc::vec::Vec;
use os_kernel::document::{DocumentAction, Node};
use os_kernel::graphics::{self, Color, DocumentLayout};

pub(super) const FILE_MANAGER_PAGE_SIZE: usize = 12;
pub(super) const EDITOR_CAPACITY: usize = 4096;
pub(super) const EDITOR_PATH_CAPACITY: usize = os_kernel::fat16::MAX_PATH_LENGTH;
pub(super) const TASKS: [DocumentAction; 5] = [
    DocumentAction::Terminal,
    DocumentAction::Files,
    DocumentAction::Editor,
    DocumentAction::Settings,
    DocumentAction::Memory,
];

#[derive(Clone, Copy)]
pub(super) struct FileItem {
    pub(super) name: [u8; 11],
    pub(super) size: u32,
    pub(super) is_directory: bool,
}

impl FileItem {
    pub(super) const EMPTY: Self = Self {
        name: [0; 11],
        size: 0,
        is_directory: false,
    };
}

#[derive(Clone, Copy)]
pub(super) struct FileIconPixels {
    pub(super) colors: [Color; 16 * 16],
    pub(super) visible: [bool; 16 * 16],
    pub(super) is_valid: bool,
}

impl FileIconPixels {
    pub(super) const EMPTY: Self = Self {
        colors: [Color::rgb(0, 0, 0); 16 * 16],
        visible: [false; 16 * 16],
        is_valid: false,
    };
}

#[derive(Clone, Copy)]
pub(super) enum PendingFileOperation {
    Create,
    Rename,
    Delete,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum EditorInputMode {
    None,
    OpenPath,
    SavePath,
}

pub(super) enum InputError {
    TooLong,
    InvalidEncoding,
}

pub(super) const HELP_NODES: [Node<'static>; 15] = [
    Node::Heading("Command reference"),
    Node::Code("help  clear  pwd  cd [path]"),
    Node::Code("mem  uptime  tasks  alloc  run [path] [args]"),
    Node::Code("ps  wait <pid>"),
    Node::Code("format yes  ls [path]  mkdir path"),
    Node::Code("cat NAME  write NAME CONTENT"),
    Node::Code("files  touch PATH  rm PATH  mv SOURCE DEST"),
    Node::Code("edit [PATH]  open home  open memory"),
    Node::Code("fault  halt"),
    Node::Paragraph("Use Tab or Up/Down to select a link, then Enter."),
    Node::Paragraph("Editor edits .TXT files; press Ctrl+S to save."),
    Node::Paragraph("Press Ctrl+Alt+T to toggle the command console."),
    Node::Link {
        label: "Return home",
        action: DocumentAction::Home,
    },
    Node::Link {
        label: "Open the memory report",
        action: DocumentAction::Memory,
    },
    Node::Rule,
];

#[derive(Clone, Copy)]
pub(super) enum Page {
    Home,
    Memory,
    Help,
    Files,
    Editor,
    Settings,
    IconPreview,
    Allocation(u64),
    Error(&'static str, &'static str),
}

pub(super) struct Navigation {
    pub(super) page: Page,
    pub(super) focused_link: Option<usize>,
    pub(super) links: DocumentLayout,
    pub(super) cursor: graphics::Cursor,
    pub(super) pointer_target: (usize, usize),
    pub(super) pointer_focus_target: Option<usize>,
    pub(super) pointer_focus_pending: bool,
    pub(super) last_cursor_tick: u64,
    pub(super) last_status_tick: u64,
    pub(super) cpu_tick_baseline: u64,
    pub(super) idle_tick_baseline: u64,
    pub(super) cpu_usage_percent: Option<u8>,
    pub(super) used_memory_bytes: Option<u64>,
    pub(super) memory_metrics_error_reported: bool,
    pub(super) display_width: usize,
    pub(super) display_height: usize,
    pub(super) display_pitch: usize,
    pub(super) display_address: u64,
    pub(super) display_bits_per_pixel: u16,
    pub(super) active_task: Option<DocumentAction>,
    pub(super) task_mask: u8,
    pub(super) window_order: [Option<DocumentAction>; TASKS.len()],
    pub(super) window_minimized_mask: u8,
    pub(super) window_maximized_mask: u8,
    pub(super) window_positions: [Option<(usize, usize)>; TASKS.len()],
    pub(super) dragging_window: Option<DocumentAction>,
    pub(super) window_drag_offset: (usize, usize),
    pub(super) start_menu_open: bool,
    pub(super) power_menu_open: bool,
    pub(super) file_directory: [u8; os_kernel::fat16::MAX_PATH_LENGTH + 1],
    pub(super) file_directory_length: usize,
    pub(super) file_manager_disk_view: bool,
    pub(super) file_items: [FileItem; FILE_MANAGER_PAGE_SIZE],
    pub(super) file_icon_pixels: Vec<FileIconPixels>,
    pub(super) disk_used_bytes: u64,
    pub(super) disk_capacity_bytes: u64,
    pub(super) file_item_count: usize,
    pub(super) file_total_count: usize,
    pub(super) file_page_offset: usize,
    pub(super) selected_file: Option<usize>,
    pub(super) last_file_click: Option<u8>,
    pub(super) last_file_click_tick: u64,
    pub(super) mouse_buttons: u8,
    pub(super) console_open: bool,
    pub(super) console_input: [u8; super::COMMAND_CAPACITY],
    pub(super) console_input_length: usize,
    pub(super) pending_file_operation: Option<PendingFileOperation>,
    pub(super) file_manager_status: Option<&'static str>,
    pub(super) preview_path: [u8; os_kernel::fat16::MAX_PATH_LENGTH + 1],
    pub(super) preview_path_length: usize,
    pub(super) preview_icon: Vec<u8>,
    pub(super) preview_icon_valid: bool,
    pub(super) editor_buffer: [u8; EDITOR_CAPACITY],
    pub(super) editor_length: usize,
    pub(super) editor_cursor: usize,
    pub(super) editor_path: [u8; EDITOR_PATH_CAPACITY],
    pub(super) editor_path_length: usize,
    pub(super) editor_path_input: [u8; EDITOR_PATH_CAPACITY],
    pub(super) editor_path_input_length: usize,
    pub(super) editor_input_mode: EditorInputMode,
    pub(super) editor_dirty: bool,
    pub(super) editor_status: &'static str,
}

impl Navigation {
    pub(super) fn new() -> Self {
        Self {
            page: Page::Home,
            focused_link: None,
            links: DocumentLayout::default(),
            cursor: graphics::Cursor::new(),
            pointer_target: (0, 0),
            pointer_focus_target: None,
            pointer_focus_pending: false,
            last_cursor_tick: 0,
            last_status_tick: 0,
            cpu_tick_baseline: 0,
            idle_tick_baseline: 0,
            cpu_usage_percent: None,
            used_memory_bytes: None,
            memory_metrics_error_reported: false,
            display_width: 0,
            display_height: 0,
            display_pitch: 0,
            display_address: 0,
            display_bits_per_pixel: 0,
            active_task: None,
            task_mask: 0,
            window_order: [None; TASKS.len()],
            window_minimized_mask: 0,
            window_maximized_mask: 0,
            window_positions: [None; TASKS.len()],
            dragging_window: None,
            window_drag_offset: (0, 0),
            start_menu_open: false,
            power_menu_open: false,
            file_directory: [0; os_kernel::fat16::MAX_PATH_LENGTH + 1],
            file_directory_length: 0,
            file_manager_disk_view: false,
            file_items: [FileItem::EMPTY; FILE_MANAGER_PAGE_SIZE],
            file_icon_pixels: Vec::new(),
            disk_used_bytes: 0,
            disk_capacity_bytes: 0,
            file_item_count: 0,
            file_total_count: 0,
            file_page_offset: 0,
            selected_file: None,
            last_file_click: None,
            last_file_click_tick: 0,
            mouse_buttons: 0,
            console_open: false,
            console_input: [0; super::COMMAND_CAPACITY],
            console_input_length: 0,
            pending_file_operation: None,
            file_manager_status: None,
            preview_path: [0; os_kernel::fat16::MAX_PATH_LENGTH + 1],
            preview_path_length: 0,
            preview_icon: Vec::new(),
            preview_icon_valid: false,
            editor_buffer: [0; EDITOR_CAPACITY],
            editor_length: 0,
            editor_cursor: 0,
            editor_path: [0; EDITOR_PATH_CAPACITY],
            editor_path_length: 0,
            editor_path_input: [0; EDITOR_PATH_CAPACITY],
            editor_path_input_length: 0,
            editor_input_mode: EditorInputMode::None,
            editor_dirty: false,
            editor_status: "Ready",
        }
    }

    pub(super) fn link_action(&self, index: usize) -> Option<DocumentAction> {
        self.links.link(index).map(|link| link.action)
    }

    pub(super) fn set_console_input(&mut self, input: &[u8]) {
        self.console_input[..input.len()].copy_from_slice(input);
        self.console_input_length = input.len();
    }

    pub(super) fn clear_console_input(&mut self) {
        self.console_input_length = 0;
    }

    pub(super) fn task_bit(task: DocumentAction) -> Option<u8> {
        Self::task_index(task).map(|index| 1 << index)
    }

    fn task_index(task: DocumentAction) -> Option<usize> {
        TASKS.iter().position(|candidate| *candidate == task)
    }

    pub(super) fn is_minimized(&self, task: DocumentAction) -> bool {
        Self::task_bit(task).is_some_and(|bit| self.window_minimized_mask & bit != 0)
    }

    pub(super) fn is_maximized(&self, task: DocumentAction) -> bool {
        Self::task_bit(task).is_some_and(|bit| self.window_maximized_mask & bit != 0)
    }

    pub(super) fn window_bounds(
        &self,
        task: DocumentAction,
        width: usize,
        height: usize,
    ) -> graphics::Rect {
        let maximized = self.is_maximized(task);
        if maximized {
            return graphics::window_bounds(width, height, true, 0);
        }
        match Self::task_index(task).and_then(|index| self.window_positions[index]) {
            Some((x, y)) => graphics::window_bounds_at(width, height, false, x, y),
            None => {
                graphics::window_bounds(width, height, false, Self::task_index(task).unwrap_or(0))
            }
        }
    }

    pub(super) fn begin_window_drag(
        &mut self,
        task: DocumentAction,
        bounds: graphics::Rect,
        x: usize,
        y: usize,
    ) -> bool {
        if self.is_maximized(task) {
            return false;
        }
        self.dragging_window = Some(task);
        self.window_drag_offset = (x.saturating_sub(bounds.x), y.saturating_sub(bounds.y));
        true
    }

    pub(super) fn drag_window(&mut self, x: usize, y: usize, width: usize, height: usize) -> bool {
        let Some(task) = self.dragging_window else {
            return false;
        };
        let Some(index) = Self::task_index(task) else {
            return false;
        };
        if self.is_maximized(task) {
            return false;
        }
        let position = graphics::window_bounds_at(
            width,
            height,
            false,
            x.saturating_sub(self.window_drag_offset.0),
            y.saturating_sub(self.window_drag_offset.1),
        );
        if self.window_positions[index] == Some((position.x, position.y)) {
            return false;
        }
        self.window_positions[index] = Some((position.x, position.y));
        true
    }

    pub(super) fn raise_task(&mut self, task: DocumentAction) {
        let Some(bit) = Self::task_bit(task) else {
            return;
        };
        let mut order = [None; TASKS.len()];
        let mut index = 0;
        for existing in self.window_order.iter().flatten().copied() {
            if existing != task && self.task_mask & Self::task_bit(existing).unwrap_or(0) != 0 {
                order[index] = Some(existing);
                index += 1;
            }
        }
        order[index] = Some(task);
        self.window_order = order;
        self.task_mask |= bit;
        self.window_minimized_mask &= !bit;
        self.active_task = Some(task);
    }

    pub(super) fn close_task(&mut self, task: DocumentAction) {
        if let Some(bit) = Self::task_bit(task) {
            self.task_mask &= !bit;
            self.window_minimized_mask &= !bit;
            self.window_maximized_mask &= !bit;
        }
        if let Some(index) = Self::task_index(task) {
            self.window_positions[index] = None;
        }
        if self.dragging_window == Some(task) {
            self.dragging_window = None;
        }
        let mut order = [None; TASKS.len()];
        let mut index = 0;
        for existing in self.window_order.iter().flatten().copied() {
            if existing != task && self.task_mask & Self::task_bit(existing).unwrap_or(0) != 0 {
                order[index] = Some(existing);
                index += 1;
            }
        }
        self.window_order = order;
        if self.active_task == Some(task) {
            self.active_task = self
                .window_order
                .iter()
                .rev()
                .flatten()
                .copied()
                .find(|candidate| !self.is_minimized(*candidate));
        }
    }

    pub(super) fn minimize_task(&mut self, task: DocumentAction) {
        if let Some(bit) = Self::task_bit(task) {
            self.window_minimized_mask |= bit;
        }
        if self.dragging_window == Some(task) {
            self.dragging_window = None;
        }
        if self.active_task == Some(task) {
            self.active_task = self
                .window_order
                .iter()
                .rev()
                .flatten()
                .copied()
                .find(|candidate| *candidate != task && !self.is_minimized(*candidate));
        }
    }

    pub(super) fn move_focus(&mut self, forward: bool) -> Option<(usize, usize)> {
        let count = self.links.link_count();
        if count == 0 {
            return None;
        }

        let index = match self.focused_link {
            Some(current) if current < count && forward => (current + 1) % count,
            Some(current) if current < count => (current + count - 1) % count,
            _ if forward => 0,
            _ => count - 1,
        };
        self.focused_link = Some(index);
        Some((index, count))
    }
}
