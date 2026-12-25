use super::{FileError, decode_result, transport::invoke_single_argument_syscall};
use os_abi::syscall as abi_syscall;

pub fn abi_version() -> Result<u32, FileError> {
    let version = invoke_single_argument_syscall(abi_syscall::GET_ABI_VERSION, 0);
    u32::try_from(decode_result(version)?).map_err(|_| FileError::TooLarge)
}

pub fn clock_ticks() -> Result<u64, FileError> {
    let result = invoke_single_argument_syscall(abi_syscall::CLOCK_TICKS, 0);
    u64::try_from(decode_result(result)?).map_err(|_| FileError::TooLarge)
}

pub fn sleep_ticks(ticks: u64) -> Result<(), FileError> {
    match decode_result(invoke_single_argument_syscall(abi_syscall::SLEEP, ticks))? {
        0 => Ok(()),
        _ => Err(FileError::Io),
    }
}

pub fn user_heap_grow_page() -> Result<*mut u8, FileError> {
    let result = invoke_single_argument_syscall(abi_syscall::USER_HEAP_GROW, 0);
    let address = usize::try_from(decode_result(result)?).map_err(|_| FileError::TooLarge)?;
    if address == 0 {
        return Err(FileError::OutOfMemory);
    }
    Ok(address as *mut u8)
}
