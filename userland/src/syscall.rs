use os_abi::error as abi_error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileError {
    Fault,
    InvalidArgument,
    NotFound,
    NoDevice,
    NotRegularFile,
    NotDirectory,
    AlreadyExists,
    NoSpace,
    ReadOnly,
    Busy,
    BadDescriptor,
    TooManyOpenFiles,
    TooLarge,
    BufferTooSmall,
    MessageTooLarge,
    WouldBlock,
    Io,
    EventOverflow,
    OutOfMemory,
    NotImplemented,
    TlsAlert,
    CertificateUntrusted,
    CertificateExpired,
    HostnameMismatch,
    TlsProtocol,
    TlsRenegotiationDisabled,
    TlsRekeyRequired,
    Other(i64),
}

#[path = "syscall/audio.rs"]
mod audio;
#[path = "syscall/filesystem.rs"]
mod filesystem;
#[path = "syscall/graphics.rs"]
mod graphics;
#[path = "syscall/input.rs"]
mod input;
#[path = "syscall/network.rs"]
mod network;
#[path = "syscall/power.rs"]
mod power;
#[path = "syscall/runtime.rs"]
mod runtime;
#[path = "syscall/transport.rs"]
mod transport;

pub use audio::{Audio, os_doom_audio_close, os_doom_audio_open, os_doom_audio_write};
pub use filesystem::{File, create_directory, read_file, write_file};
pub use graphics::{Surface, graphics_info};
pub use input::Input;
pub use network::{
    TcpSocket, TlsSession, UdpSocket, dns_abi_version, dns_resolve, socket_abi_version,
    tls_abi_version,
};
pub use power::{reboot, shutdown};
pub use runtime::{abi_version, clock_ticks, sleep_ticks, user_heap_grow_page};
pub(crate) use transport::{invoke_descriptor_syscall, invoke_single_argument_syscall};

fn decode_result(result: i64) -> Result<usize, FileError> {
    if result >= 0 {
        return usize::try_from(result).map_err(|_| FileError::TooLarge);
    }
    Err(match result {
        abi_error::NO_ENTRY => FileError::NotFound,
        abi_error::IO => FileError::Io,
        abi_error::FILE_TOO_LARGE => FileError::TooLarge,
        abi_error::FAULT => FileError::Fault,
        abi_error::BUSY => FileError::Busy,
        abi_error::EXISTS => FileError::AlreadyExists,
        abi_error::NOT_DIRECTORY => FileError::NotDirectory,
        abi_error::NO_DEVICE => FileError::NoDevice,
        abi_error::TOO_MANY_OPEN_FILES => FileError::TooManyOpenFiles,
        abi_error::BAD_DESCRIPTOR => FileError::BadDescriptor,
        abi_error::NOT_REGULAR_FILE => FileError::NotRegularFile,
        abi_error::INVALID_ARGUMENT => FileError::InvalidArgument,
        abi_error::NO_SPACE => FileError::NoSpace,
        abi_error::READ_ONLY => FileError::ReadOnly,
        abi_error::BUFFER_TOO_SMALL => FileError::BufferTooSmall,
        abi_error::EVENT_OVERFLOW => FileError::EventOverflow,
        abi_error::NO_MEMORY => FileError::OutOfMemory,
        abi_error::WOULD_BLOCK => FileError::WouldBlock,
        abi_error::NOT_IMPLEMENTED => FileError::NotImplemented,
        abi_error::TLS_ALERT => FileError::TlsAlert,
        abi_error::CERTIFICATE_UNTRUSTED => FileError::CertificateUntrusted,
        abi_error::CERTIFICATE_EXPIRED => FileError::CertificateExpired,
        abi_error::HOSTNAME_MISMATCH => FileError::HostnameMismatch,
        abi_error::TLS_PROTOCOL => FileError::TlsProtocol,
        abi_error::TLS_RENEGOTIATION_DISABLED => FileError::TlsRenegotiationDisabled,
        abi_error::TLS_REKEY_REQUIRED => FileError::TlsRekeyRequired,
        code => FileError::Other(code),
    })
}
