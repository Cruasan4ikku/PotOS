use super::{FileError, decode_result, transport::invoke_single_argument_syscall};
use os_abi::syscall as abi_syscall;

pub fn shutdown() -> Result<(), FileError> {
    decode_result(invoke_single_argument_syscall(abi_syscall::SHUTDOWN, 0)).map(|_| ())
}

pub fn reboot() -> Result<(), FileError> {
    decode_result(invoke_single_argument_syscall(abi_syscall::REBOOT, 0)).map(|_| ())
}
