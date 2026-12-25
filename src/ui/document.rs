#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocumentAction {
    Home,
    Memory,
    Help,
    Terminal,
    Files,
    Editor,
    Settings,
    Doom,
    StartMenu,
    PowerMenu,
    WindowClose,
    WindowMinimize,
    WindowMaximize,
    Shutdown,
    Reboot,
    FileManagerItem(u8),
    FileManagerParent,
    FileManagerRefresh,
    FileManagerNewFile,
    FileManagerRename,
    FileManagerDelete,
    FileManagerPrevious,
    FileManagerNext,
    FileManagerBack,
    FileManagerThisPc,
    FileManagerRoot,
    EditorNew,
    EditorOpen,
    EditorSave,
    EditorTextArea,
    SettingsVolumeDown,
    SettingsVolumeUp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NumberFormat {
    Decimal,
    Hexadecimal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Node<'a> {
    Heading(&'a str),
    Paragraph(&'a str),
    Code(&'a str),
    Link {
        label: &'a str,
        action: DocumentAction,
    },
    Metric {
        label: &'a str,
        value: u64,
        format: NumberFormat,
        unit: &'a str,
    },
    Rule,
}

pub struct Document<'a> {
    pub title: &'a str,
    pub nodes: &'a [Node<'a>],
}
