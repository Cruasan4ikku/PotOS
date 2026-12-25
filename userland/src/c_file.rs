use core::ffi::{c_char, c_void};

use crate::syscall::{invoke_descriptor_syscall, invoke_single_argument_syscall};
use os_abi::syscall as abi_syscall;

#[unsafe(no_mangle)]
pub extern "C" fn os_file_open(path: *const c_char, path_length: usize) -> i64 {
    invoke_descriptor_syscall(abi_syscall::FILE_OPEN, path as u64, path_length as u64, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn os_file_create(path: *const c_char, path_length: usize) -> i64 {
    invoke_descriptor_syscall(abi_syscall::FILE_CREATE, path as u64, path_length as u64, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn os_file_create_directory(path: *const c_char, path_length: usize) -> i64 {
    invoke_descriptor_syscall(
        abi_syscall::FILE_CREATE_DIRECTORY,
        path as u64,
        path_length as u64,
        0,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn os_file_read(
    descriptor: u64,
    output: *mut c_void,
    output_capacity: usize,
) -> i64 {
    invoke_descriptor_syscall(
        abi_syscall::FILE_READ_HANDLE,
        descriptor,
        output as u64,
        output_capacity,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn os_file_write(
    descriptor: u64,
    contents: *const c_void,
    contents_length: usize,
) -> i64 {
    invoke_descriptor_syscall(
        abi_syscall::FILE_WRITE_HANDLE,
        descriptor,
        contents as u64,
        contents_length,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn os_file_seek(descriptor: u64, offset: u64) -> i64 {
    invoke_descriptor_syscall(abi_syscall::FILE_SEEK, descriptor, offset, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn os_file_size(descriptor: u64) -> i64 {
    invoke_descriptor_syscall(abi_syscall::FILE_SIZE, descriptor, 0, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn os_file_close(descriptor: u64) -> i64 {
    invoke_single_argument_syscall(abi_syscall::FILE_CLOSE, descriptor)
}
