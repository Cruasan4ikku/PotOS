use super::{
    FileError, decode_result,
    transport::{
        invoke_descriptor_syscall, invoke_five_argument_syscall, invoke_four_argument_syscall,
        invoke_single_argument_syscall, invoke_three_argument_syscall,
    },
};
use core::arch::asm;
use os_abi::{
    DNS_MAX_NAME_LENGTH, SOCKET_ABI_VERSION, SOCKET_MAX_DATAGRAM_BYTES, SOCKET_PROTOCOL_UDP,
    SocketAddressV4, error as abi_error, syscall as abi_syscall,
};

pub struct UdpSocket {
    descriptor: usize,
}

impl UdpSocket {
    pub fn open() -> Result<Self, FileError> {
        if socket_abi_version()? != SOCKET_ABI_VERSION {
            return Err(FileError::NotImplemented);
        }
        let descriptor = decode_result(invoke_single_argument_syscall(
            abi_syscall::SOCKET_OPEN,
            SOCKET_PROTOCOL_UDP,
        ))?;
        if descriptor == 0 {
            return Err(FileError::Io);
        }
        Ok(Self { descriptor })
    }

    pub fn bind(&mut self, local_address: &SocketAddressV4) -> Result<(), FileError> {
        match decode_result(invoke_descriptor_syscall(
            abi_syscall::SOCKET_BIND,
            self.descriptor as u64,
            local_address as *const SocketAddressV4 as u64,
            0,
        ))? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }

    pub fn send_to(
        &mut self,
        destination: &SocketAddressV4,
        payload: &[u8],
    ) -> Result<usize, FileError> {
        if payload.len() > SOCKET_MAX_DATAGRAM_BYTES {
            return Err(FileError::TooLarge);
        }
        decode_result(invoke_four_argument_syscall(
            abi_syscall::SOCKET_SEND_TO,
            self.descriptor as u64,
            destination as *const SocketAddressV4 as u64,
            payload.as_ptr() as u64,
            payload.len() as u64,
        ))
    }

    pub fn receive_from(
        &mut self,
        source: &mut SocketAddressV4,
        output: &mut [u8],
        required_length: &mut usize,
    ) -> Result<usize, FileError> {
        if output.len() > SOCKET_MAX_DATAGRAM_BYTES {
            return Err(FileError::InvalidArgument);
        }
        *required_length = 0;
        let result = invoke_five_argument_syscall(
            abi_syscall::SOCKET_RECEIVE_FROM,
            self.descriptor as u64,
            source as *mut SocketAddressV4 as u64,
            output.as_mut_ptr() as u64,
            output.len() as u64,
            required_length as *mut usize as u64,
        );
        if result == abi_error::MESSAGE_TOO_LARGE {
            return Err(FileError::MessageTooLarge);
        }
        decode_result(result)
    }

    pub fn close(self) -> Result<(), FileError> {
        match decode_result(invoke_single_argument_syscall(
            abi_syscall::SOCKET_CLOSE,
            self.descriptor as u64,
        ))? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }
}

pub fn socket_abi_version() -> Result<u32, FileError> {
    let version = invoke_single_argument_syscall(abi_syscall::SOCKET_GET_ABI_VERSION, 0);
    u32::try_from(decode_result(version)?).map_err(|_| FileError::TooLarge)
}

pub fn tls_abi_version() -> Result<u32, FileError> {
    let version = invoke_single_argument_syscall(abi_syscall::TLS_GET_ABI_VERSION, 0);
    u32::try_from(decode_result(version)?).map_err(|_| FileError::TooLarge)
}

pub fn dns_abi_version() -> Result<u32, FileError> {
    let version = invoke_single_argument_syscall(abi_syscall::DNS_GET_ABI_VERSION, 0);
    u32::try_from(decode_result(version)?).map_err(|_| FileError::TooLarge)
}

pub struct TlsSession {
    descriptor: usize,
}

impl TlsSession {
    pub fn open(profile: u32) -> Result<Self, FileError> {
        let descriptor = decode_result(invoke_single_argument_syscall(
            abi_syscall::TLS_OPEN,
            u64::from(profile),
        ))?;
        if descriptor == 0 {
            return Err(FileError::Io);
        }
        Ok(Self { descriptor })
    }

    pub fn config_trust(&mut self, der: &[u8]) -> Result<(), FileError> {
        match decode_result(invoke_three_argument_syscall(
            abi_syscall::TLS_CONFIG_TRUST,
            self.descriptor as u64,
            der.as_ptr() as u64,
            der.len() as u64,
        ))? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }

    pub fn connect(&mut self, remote: &SocketAddressV4) -> Result<(), FileError> {
        match decode_result(invoke_descriptor_syscall(
            abi_syscall::TLS_CONNECT,
            self.descriptor as u64,
            remote as *const SocketAddressV4 as u64,
            0,
        ))? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }

    pub fn write(&mut self, payload: &[u8]) -> Result<usize, FileError> {
        decode_result(invoke_three_argument_syscall(
            abi_syscall::TLS_WRITE,
            self.descriptor as u64,
            payload.as_ptr() as u64,
            payload.len() as u64,
        ))
    }

    pub fn read(&mut self, output: &mut [u8]) -> Result<usize, FileError> {
        decode_result(invoke_three_argument_syscall(
            abi_syscall::TLS_READ,
            self.descriptor as u64,
            output.as_mut_ptr() as u64,
            output.len() as u64,
        ))
    }

    pub fn close(self) -> Result<(), FileError> {
        match decode_result(invoke_single_argument_syscall(
            abi_syscall::TLS_CLOSE,
            self.descriptor as u64,
        ))? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }
}

pub fn dns_resolve(name: &str) -> Result<[u8; 4], FileError> {
    if name.is_empty() || name.len() > DNS_MAX_NAME_LENGTH {
        return Err(FileError::InvalidArgument);
    }
    let mut output = [0; 4];
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::DNS_RESOLVE => result,
            in("rdi") name.as_ptr() as u64,
            in("rsi") name.len() as u64,
            in("rdx") output.as_mut_ptr() as u64,
            options(nostack)
        );
    }
    match decode_result(result as i64)? {
        4 => Ok(output),
        _ => Err(FileError::Io),
    }
}

pub struct TcpSocket {
    descriptor: usize,
}

impl TcpSocket {
    pub fn open() -> Result<Self, FileError> {
        let descriptor = decode_result(invoke_single_argument_syscall(
            abi_syscall::SOCKET_OPEN,
            os_abi::SOCKET_PROTOCOL_TCP,
        ))?;
        if descriptor == 0 {
            return Err(FileError::Io);
        }
        Ok(Self { descriptor })
    }

    pub fn connect(&mut self, remote: &SocketAddressV4) -> Result<bool, FileError> {
        match decode_result(invoke_descriptor_syscall(
            abi_syscall::TCP_CONNECT,
            self.descriptor as u64,
            remote as *const SocketAddressV4 as u64,
            0,
        )) {
            Ok(0) => Ok(true),
            Err(FileError::WouldBlock) => Ok(false),
            result => result.map(|_| false),
        }
    }

    pub fn send(&mut self, payload: &[u8]) -> Result<usize, FileError> {
        if payload.is_empty() || payload.len() > SOCKET_MAX_DATAGRAM_BYTES {
            return Err(FileError::InvalidArgument);
        }
        decode_result(invoke_three_argument_syscall(
            abi_syscall::TCP_SEND,
            self.descriptor as u64,
            payload.as_ptr() as u64,
            payload.len() as u64,
        ))
    }

    pub fn receive(&mut self, output: &mut [u8]) -> Result<usize, FileError> {
        if output.len() > SOCKET_MAX_DATAGRAM_BYTES {
            return Err(FileError::InvalidArgument);
        }
        decode_result(invoke_three_argument_syscall(
            abi_syscall::TCP_RECEIVE,
            self.descriptor as u64,
            output.as_mut_ptr() as u64,
            output.len() as u64,
        ))
    }

    pub fn close(self) -> Result<(), FileError> {
        match decode_result(invoke_single_argument_syscall(
            abi_syscall::SOCKET_CLOSE,
            self.descriptor as u64,
        ))? {
            0 => Ok(()),
            _ => Err(FileError::Io),
        }
    }
}
