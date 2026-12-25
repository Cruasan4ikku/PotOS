use super::ico::{self, Error};
use super::{Canvas, Color, FILE_ICON_HIGHLIGHT, FILE_ICON_MID, FILE_ICON_SHADOW};
use crate::document::DocumentAction;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileIcon {
    Folder,
    Home,
    ThisPc,
    Desktop,
    Trash,
    Disk,
    Documents,
    Up,
    Refresh,
    CreateFile,
    Rename,
    Executable,
    Text,
    Generic,
    Plus,
}

impl FileIcon {
    fn data(self) -> Option<&'static [u8]> {
        match self {
            Self::Home => Some(include_bytes!("../../../assets/icons/home.ico")),
            Self::ThisPc => Some(include_bytes!("../../../assets/icons/this pc.ico")),
            Self::Desktop => Some(include_bytes!("../../../assets/icons/dekstop.ico")),
            Self::Trash => Some(include_bytes!("../../../assets/icons/delete.ico")),
            Self::Disk => Some(include_bytes!("../../../assets/icons/disk.ico")),
            Self::Documents => Some(include_bytes!("../../../assets/icons/documents.ico")),
            Self::Up => Some(include_bytes!("../../../assets/icons/up.ico")),
            Self::Refresh => Some(include_bytes!("../../../assets/icons/refresh.ico")),
            Self::CreateFile => Some(include_bytes!("../../../assets/icons/create file.ico")),
            Self::Rename => Some(include_bytes!("../../../assets/icons/rename.ico")),
            Self::Folder | Self::Executable | Self::Text | Self::Generic | Self::Plus => None,
        }
    }
}

pub(super) fn draw_file_icon(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    size: usize,
    icon: FileIcon,
) {
    if size == 0 {
        return;
    }

    if let Some(data) = icon.data() {
        if let Err(error) = ico::draw_tinted(canvas, x, y, size, data) {
            panic!("failed to render file-manager {icon:?} ICO: {error:?}");
        }
        return;
    }

    let fill = |canvas: &mut dyn Canvas, left, top, width, height, color| {
        let x0 = left * size / 16;
        let y0 = top * size / 16;
        let x1 = (left + width) * size / 16;
        let y1 = (top + height) * size / 16;
        canvas.fill_rect(x + x0, y + y0, x1 - x0, y1 - y0, color);
    };
    let blue = FILE_ICON_MID;
    let highlight = FILE_ICON_HIGHLIGHT;
    let shadow = FILE_ICON_SHADOW;
    let dark = Color::rgb(48, 65, 84);
    let paper = Color::rgb(190, 203, 218);
    match icon {
        FileIcon::Folder => {
            fill(canvas, 2, 3, 7, 3, shadow);
            fill(canvas, 1, 5, 14, 9, blue);
            fill(canvas, 2, 6, 12, 2, highlight);
            fill(canvas, 2, 13, 12, 1, shadow);
        }
        FileIcon::Executable => {
            fill(canvas, 3, 1, 10, 14, paper);
            fill(canvas, 5, 4, 6, 1, shadow);
            fill(canvas, 5, 7, 2, 2, dark);
            fill(canvas, 8, 8, 3, 1, dark);
            fill(canvas, 5, 10, 6, 1, shadow);
        }
        FileIcon::Text => {
            fill(canvas, 3, 1, 10, 14, paper);
            fill(canvas, 5, 4, 6, 1, shadow);
            fill(canvas, 5, 7, 6, 1, shadow);
            fill(canvas, 5, 10, 6, 1, shadow);
            fill(canvas, 5, 13, 4, 1, shadow);
        }
        FileIcon::Generic => {
            fill(canvas, 3, 1, 10, 14, paper);
            fill(canvas, 5, 5, 6, 1, shadow);
            fill(canvas, 5, 8, 6, 1, shadow);
            fill(canvas, 5, 11, 6, 1, shadow);
        }
        FileIcon::Plus => {
            fill(canvas, 7, 2, 2, 12, highlight);
            fill(canvas, 2, 7, 12, 2, highlight);
        }
        FileIcon::Home
        | FileIcon::ThisPc
        | FileIcon::Desktop
        | FileIcon::Trash
        | FileIcon::Disk
        | FileIcon::Documents
        | FileIcon::Up
        | FileIcon::Refresh
        | FileIcon::CreateFile
        | FileIcon::Rename => unreachable!(),
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Icon {
    Start,
    Terminal,
    Files,
    Editor,
    Settings,
    System,
    Game,
    Power,
    Restart,
}

impl Icon {
    fn from_action(action: DocumentAction) -> Option<Self> {
        match action {
            DocumentAction::Terminal | DocumentAction::Help => Some(Self::Terminal),
            DocumentAction::Files => Some(Self::Files),
            DocumentAction::Editor => Some(Self::Editor),
            DocumentAction::Settings => Some(Self::Settings),
            DocumentAction::Memory => Some(Self::System),
            DocumentAction::Doom => Some(Self::Game),
            DocumentAction::Shutdown => Some(Self::Power),
            DocumentAction::Reboot => Some(Self::Restart),
            _ => None,
        }
    }

    pub(super) fn data(self) -> &'static [u8] {
        match self {
            Self::Start => include_bytes!("../../../assets/icons/start.ico"),
            Self::Terminal => include_bytes!("../../../assets/icons/terminal.ico"),
            Self::Files => include_bytes!("../../../assets/icons/files.ico"),
            Self::Editor => include_bytes!("../../../assets/icons/editor.ico"),
            Self::Settings => include_bytes!("../../../assets/icons/settings.ico"),
            Self::System => include_bytes!("../../../assets/icons/system.ico"),
            Self::Game => include_bytes!("../../../assets/icons/game.ico"),
            Self::Power => include_bytes!("../../../assets/icons/power.ico"),
            Self::Restart => include_bytes!("../../../assets/icons/restart.ico"),
        }
    }
}

pub(super) fn draw_action_icon(
    canvas: &mut impl Canvas,
    x: usize,
    y: usize,
    size: usize,
    action: DocumentAction,
) {
    if let Some(icon) = Icon::from_action(action) {
        draw_icon(canvas, x, y, size, icon);
    }
}

pub(super) fn draw_icon(canvas: &mut impl Canvas, x: usize, y: usize, size: usize, icon: Icon) {
    if size == 0 {
        return;
    }

    if let Err(error) = ico::draw(canvas, x, y, size, icon.data()) {
        report_invalid_builtin_icon(icon, error);
    }
}

fn report_invalid_builtin_icon(icon: Icon, error: Error) -> ! {
    panic!("failed to render built-in {icon:?} ICO: {error:?}")
}
