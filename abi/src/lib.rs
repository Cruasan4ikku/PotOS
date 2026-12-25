#![no_std]

pub const ABI_VERSION: u32 = 1;

pub mod syscall {
    pub const WRITE: u64 = 1;
    pub const YIELD: u64 = 2;
    pub const EXIT: u64 = 3;
    pub const SLEEP: u64 = 4;
    pub const FILE_READ: u64 = 5;
    pub const FILE_WRITE: u64 = 6;
    pub const FILE_OPEN: u64 = 7;
    pub const FILE_CREATE: u64 = 8;
    pub const FILE_READ_HANDLE: u64 = 9;
    pub const FILE_WRITE_HANDLE: u64 = 10;
    pub const FILE_CLOSE: u64 = 11;
    pub const FILE_CREATE_DIRECTORY: u64 = 12;
    pub const GET_ABI_VERSION: u64 = 13;
    pub const INPUT_OPEN: u64 = 14;
    pub const INPUT_READ_EVENT: u64 = 15;
    pub const INPUT_CLOSE: u64 = 16;
    pub const GRAPHICS_INFO: u64 = 17;
    pub const GRAPHICS_CREATE_SURFACE: u64 = 18;
    pub const GRAPHICS_UPLOAD_SURFACE: u64 = 19;
    pub const GRAPHICS_PRESENT_SURFACE: u64 = 20;
    pub const GRAPHICS_CLOSE_SURFACE: u64 = 21;
    pub const GRAPHICS_FILL_RECT: u64 = 22;
    pub const GRAPHICS_DRAW_TEXT: u64 = 23;
    pub const GRAPHICS_DOCUMENT_RENDER: u64 = 24;
    pub const GRAPHICS_DOCUMENT_HIT_TEST: u64 = 25;
    pub const AUDIO_OPEN: u64 = 26;
    pub const AUDIO_WRITE: u64 = 27;
    pub const AUDIO_CLOSE: u64 = 28;
    pub const SOCKET_GET_ABI_VERSION: u64 = 29;
    pub const SOCKET_OPEN: u64 = 30;
    pub const SOCKET_BIND: u64 = 31;
    pub const SOCKET_SEND_TO: u64 = 32;
    pub const SOCKET_RECEIVE_FROM: u64 = 33;
    pub const SOCKET_CLOSE: u64 = 34;
    pub const DNS_GET_ABI_VERSION: u64 = 35;
    pub const DNS_RESOLVE: u64 = 36;
    pub const TCP_CONNECT: u64 = 37;
    pub const TCP_SEND: u64 = 38;
    pub const TCP_RECEIVE: u64 = 39;
    pub const TLS_GET_ABI_VERSION: u64 = 40;
    pub const TLS_OPEN: u64 = 41;
    pub const TLS_CONFIG_TRUST: u64 = 42;
    pub const TLS_CONNECT: u64 = 43;
    pub const TLS_WRITE: u64 = 44;
    pub const TLS_READ: u64 = 45;
    pub const TLS_CLOSE: u64 = 46;
    pub const CLOCK_TICKS: u64 = 47;
    pub const FILE_SEEK: u64 = 48;
    pub const GRAPHICS_UPLOAD_INDEXED: u64 = 49;
    pub const USER_HEAP_GROW: u64 = 50;
    pub const FILE_SIZE: u64 = 51;
    pub const SHUTDOWN: u64 = 52;
    pub const REBOOT: u64 = 53;
}

pub const USER_HEAP_PAGE_SIZE: usize = 4096;
pub const USER_HEAP_MAX_PAGES: usize = 2048;

pub const SOCKET_ABI_VERSION: u32 = 1;
pub const DNS_ABI_VERSION: u32 = 1;
pub const TLS_ABI_VERSION: u32 = 1;
pub const TLS_PROFILE_TLS13_ONLY: u32 = 1;
pub const TLS_CIPHER_AES_128_GCM_SHA256: u16 = 0x1301;
pub const TLS_CIPHER_AES_256_GCM_SHA384: u16 = 0x1302;
pub const SOCKET_PROTOCOL_UDP: u64 = 1;
pub const SOCKET_PROTOCOL_TCP: u64 = 2;
pub const SOCKET_ADDRESS_VERSION: u32 = 1;
pub const SOCKET_ADDRESS_FAMILY_IPV4: u16 = 2;
pub const SOCKET_MAX_DATAGRAM_BYTES: usize = 512;
pub const DNS_MAX_NAME_LENGTH: usize = 253;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct SocketAddressV4 {
    pub size: u32,
    pub version: u32,
    pub family: u16,
    pub port_be: [u8; 2],
    pub address: [u8; 4],
}

impl SocketAddressV4 {
    pub const fn new(address: [u8; 4], port: u16) -> Self {
        Self {
            size: core::mem::size_of::<Self>() as u32,
            version: SOCKET_ADDRESS_VERSION,
            family: SOCKET_ADDRESS_FAMILY_IPV4,
            port_be: port.to_be_bytes(),
            address,
        }
    }

    pub const fn port(&self) -> u16 {
        u16::from_be_bytes(self.port_be)
    }
}

impl Default for SocketAddressV4 {
    fn default() -> Self {
        Self::new([0; 4], 0)
    }
}

const _: [(); 16] = [(); core::mem::size_of::<SocketAddressV4>()];

pub const AUDIO_SAMPLE_RATE_HZ: u32 = 48_000;
pub const AUDIO_CHANNELS: u32 = 2;
pub const AUDIO_MAX_WRITE_BYTES: usize = 4_096;

pub mod error {
    pub const NO_DEVICE: i64 = -19;
    pub const NO_MEMORY: i64 = -12;
    pub const NO_ENTRY: i64 = -2;
    pub const IO: i64 = -5;
    pub const BAD_DESCRIPTOR: i64 = -9;
    pub const FAULT: i64 = -14;
    pub const BUSY: i64 = -16;
    pub const EXISTS: i64 = -17;
    pub const NOT_DIRECTORY: i64 = -20;
    pub const NOT_REGULAR_FILE: i64 = -21;
    pub const INVALID_ARGUMENT: i64 = -22;
    pub const TOO_MANY_OPEN_FILES: i64 = -24;
    pub const NO_SPACE: i64 = -28;
    pub const READ_ONLY: i64 = -30;
    pub const FILE_TOO_LARGE: i64 = -7;
    pub const BUFFER_TOO_SMALL: i64 = -90;
    pub const MESSAGE_TOO_LARGE: i64 = BUFFER_TOO_SMALL;
    pub const WOULD_BLOCK: i64 = -11;
    pub const EVENT_OVERFLOW: i64 = -75;
    pub const NOT_IMPLEMENTED: i64 = -38;
    pub const TLS_ALERT: i64 = -40;
    pub const CERTIFICATE_UNTRUSTED: i64 = -41;
    pub const CERTIFICATE_EXPIRED: i64 = -42;
    pub const HOSTNAME_MISMATCH: i64 = -43;
    pub const TLS_PROTOCOL: i64 = -44;
    pub const TLS_RENEGOTIATION_DISABLED: i64 = -45;
    pub const TLS_REKEY_REQUIRED: i64 = -46;
}

pub const INPUT_EVENT_KEY_DOWN: u32 = 1;
pub const INPUT_EVENT_POINTER: u32 = 2;
pub const INPUT_EVENT_KEY_UP: u32 = 3;

pub const KEY_BACKSPACE: u32 = 8;
pub const KEY_TAB: u32 = 9;
pub const KEY_ENTER: u32 = 13;
pub const KEY_ESCAPE: u32 = 0x102;
pub const KEY_ARROW_UP: u32 = 0x100;
pub const KEY_ARROW_DOWN: u32 = 0x101;
pub const KEY_ARROW_LEFT: u32 = 0x103;
pub const KEY_ARROW_RIGHT: u32 = 0x104;
pub const KEY_CONTROL: u32 = 0x105;
pub const KEY_SHIFT: u32 = 0x106;
pub const KEY_ALT: u32 = 0x107;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct InputEvent {
    pub kind: u32,
    pub code: u32,
    pub value: i32,
    pub value2: i32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct GraphicsInfo {
    pub width: u32,
    pub height: u32,
    pub pitch: u32,
    pub format: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct GraphicsIndexedUpload {
    pub pixels_ptr: u64,
    pub pixels_len: u64,
    pub palette_ptr: u64,
    pub palette_entries: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct GraphicsText {
    pub x: u32,
    pub y: u32,
    pub color: u32,
    pub text_ptr: u64,
    pub text_len: u32,
    pub scale: u32,
}

pub const DOCUMENT_HEADING: u32 = 1;
pub const DOCUMENT_PARAGRAPH: u32 = 2;
pub const DOCUMENT_CODE: u32 = 3;
pub const DOCUMENT_LINK: u32 = 4;
pub const DOCUMENT_RULE: u32 = 5;

pub const DOCUMENT_ACTION_HOME: u32 = 1;
pub const DOCUMENT_ACTION_MEMORY: u32 = 2;
pub const DOCUMENT_ACTION_HELP: u32 = 3;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct GraphicsDocumentNode {
    pub kind: u32,
    pub action: u32,
    pub text_ptr: u64,
    pub text_len: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(C)]
pub struct GraphicsDocument {
    pub title_ptr: u64,
    pub title_len: u32,
    pub nodes_ptr: u64,
    pub node_count: u32,
}

impl InputEvent {
    pub const EMPTY: Self = Self {
        kind: 0,
        code: 0,
        value: 0,
        value2: 0,
    };
}
