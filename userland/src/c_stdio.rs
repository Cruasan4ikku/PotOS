use core::ffi::c_void;

use crate::syscall::invoke_descriptor_syscall;
use os_abi::syscall as abi_syscall;

#[unsafe(no_mangle)]
pub extern "C" fn os_console_write(contents: *const c_void, length: usize) -> i64 {
    invoke_descriptor_syscall(abi_syscall::WRITE, contents as u64, length as u64, 0)
}
