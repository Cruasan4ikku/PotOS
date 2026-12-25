use core::sync::atomic::Ordering;

use os_abi::{error as abi_error, syscall as abi_syscall};

const USER_TEST_EXIT_SYSCALL: u64 = 0x0052_5354;
const MAX_SYSCALL_WRITE: usize = 256;
const REGISTER_RDI: usize = 8;
const REGISTER_RSI: usize = 9;
const REGISTER_RDX: usize = 12;
const REGISTER_RCX: usize = 13;
const REGISTER_RAX: usize = 14;
const REGISTER_R8: usize = 7;
const INTERRUPT_CODE_SEGMENT: usize = 17;

pub(super) fn handle_user_syscall(saved_registers: *mut u64) -> u64 {
    let user_code_segment = unsafe { saved_registers.add(INTERRUPT_CODE_SEGMENT).read() };
    if user_code_segment & 3 != 3 {
        super::halt();
    }

    let syscall = unsafe { saved_registers.add(REGISTER_RAX).read() };
    if super::assembly::USER_TEST_ACTIVE.load(Ordering::Acquire)
        && syscall == USER_TEST_EXIT_SYSCALL
    {
        crate::serial::write_str("Ring 3: syscall gate entered\r\n");
        unsafe {
            core::ptr::addr_of_mut!(super::assembly::USER_TEST_RESULT).write_volatile(1);
        }
        return 1;
    }

    let result = match syscall {
        abi_syscall::WRITE => {
            let source = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let length = unsafe { saved_registers.add(REGISTER_RSI).read() } as usize;
            if length > MAX_SYSCALL_WRITE {
                abi_error::INVALID_ARGUMENT as u64
            } else {
                let mut buffer = [0; MAX_SYSCALL_WRITE];
                if crate::scheduler::copy_from_current_user(source, &mut buffer[..length]).is_err()
                {
                    abi_error::FAULT as u64
                } else {
                    crate::serial::write_bytes(&buffer[..length]);
                    length as u64
                }
            }
        }
        abi_syscall::YIELD => {
            crate::scheduler::yield_current_user_task();
            0
        }
        abi_syscall::SLEEP => {
            let ticks = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::scheduler::sleep_current_user_task(ticks);
            0
        }
        abi_syscall::CLOCK_TICKS => super::timer_ticks(),
        abi_syscall::SHUTDOWN => crate::power::shutdown(),
        abi_syscall::REBOOT => crate::power::reboot(),
        abi_syscall::USER_HEAP_GROW => match crate::scheduler::grow_current_user_heap_page() {
            Ok(address) => address,
            Err(_) => abi_error::NO_MEMORY as u64,
        },
        abi_syscall::FILE_READ => {
            let name = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let name_length = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let output = unsafe { saved_registers.add(REGISTER_RDX).read() };
            let output_capacity = unsafe { saved_registers.add(REGISTER_RCX).read() };
            crate::fs_service::syscall_read_file(name, name_length, output, output_capacity)
        }
        abi_syscall::FILE_WRITE => {
            let name = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let name_length = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let contents = unsafe { saved_registers.add(REGISTER_RDX).read() };
            let contents_length = unsafe { saved_registers.add(REGISTER_RCX).read() };
            crate::fs_service::syscall_write_file(name, name_length, contents, contents_length)
        }
        abi_syscall::FILE_OPEN => {
            let name = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let name_length = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::fs_service::syscall_open_read(name, name_length)
        }
        abi_syscall::FILE_CREATE => {
            let name = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let name_length = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::fs_service::syscall_create_file(name, name_length)
        }
        abi_syscall::FILE_READ_HANDLE => {
            let descriptor = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let output = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let output_capacity = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::fs_service::syscall_read_handle(descriptor, output, output_capacity)
        }
        abi_syscall::FILE_SEEK => {
            let descriptor = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let offset = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::fs_service::syscall_seek_handle(descriptor, offset)
        }
        abi_syscall::FILE_SIZE => {
            let descriptor = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::fs_service::syscall_file_size(descriptor)
        }
        abi_syscall::FILE_WRITE_HANDLE => {
            let descriptor = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let contents = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let contents_length = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::fs_service::syscall_write_handle(descriptor, contents, contents_length)
        }
        abi_syscall::FILE_CLOSE => {
            let descriptor = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::fs_service::syscall_close_handle(descriptor)
        }
        abi_syscall::FILE_CREATE_DIRECTORY => {
            let path = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let path_length = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::fs_service::syscall_create_directory(path, path_length)
        }
        abi_syscall::GET_ABI_VERSION => u64::from(os_abi::ABI_VERSION),
        abi_syscall::INPUT_OPEN => crate::input_service::syscall_open(),
        abi_syscall::INPUT_READ_EVENT => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let output = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let output_capacity = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::input_service::syscall_read_event(handle, output, output_capacity)
        }
        abi_syscall::INPUT_CLOSE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::input_service::syscall_close(handle)
        }
        abi_syscall::GRAPHICS_INFO => {
            let output = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::graphics_service::syscall_info(output)
        }
        abi_syscall::GRAPHICS_CREATE_SURFACE => {
            let width = unsafe { saved_registers.add(REGISTER_RDI).read() } as u32;
            let height = unsafe { saved_registers.add(REGISTER_RSI).read() } as u32;
            crate::graphics_service::syscall_create_surface(width, height)
        }
        abi_syscall::GRAPHICS_UPLOAD_SURFACE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let buffer = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let length = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::graphics_service::syscall_upload_surface(handle, buffer, length)
        }
        abi_syscall::GRAPHICS_UPLOAD_INDEXED => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let upload = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::graphics_service::syscall_upload_indexed_surface(handle, upload)
        }
        abi_syscall::GRAPHICS_PRESENT_SURFACE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let x = unsafe { saved_registers.add(REGISTER_RSI).read() } as u32;
            let y = unsafe { saved_registers.add(REGISTER_RDX).read() } as u32;
            crate::graphics_service::syscall_present_surface(handle, x, y)
        }
        abi_syscall::GRAPHICS_CLOSE_SURFACE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::graphics_service::syscall_close_surface(handle)
        }
        abi_syscall::GRAPHICS_FILL_RECT => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let origin = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let size = unsafe { saved_registers.add(REGISTER_RDX).read() };
            let color = unsafe { saved_registers.add(REGISTER_RCX).read() } as u32;
            crate::graphics_service::syscall_fill_rect(handle, origin, size, color)
        }
        abi_syscall::GRAPHICS_DRAW_TEXT => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let text = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::graphics_service::syscall_draw_text(handle, text)
        }
        abi_syscall::GRAPHICS_DOCUMENT_RENDER => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let document = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::graphics_service::syscall_document_render(handle, document)
        }
        abi_syscall::GRAPHICS_DOCUMENT_HIT_TEST => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let x = unsafe { saved_registers.add(REGISTER_RSI).read() } as u32;
            let y = unsafe { saved_registers.add(REGISTER_RDX).read() } as u32;
            crate::graphics_service::syscall_document_hit_test(handle, x, y)
        }
        abi_syscall::AUDIO_OPEN => crate::audio_service::syscall_open(),
        abi_syscall::AUDIO_WRITE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let buffer = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let length = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::audio_service::syscall_write(handle, buffer, length)
        }
        abi_syscall::AUDIO_CLOSE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::audio_service::syscall_close(handle)
        }
        abi_syscall::SOCKET_GET_ABI_VERSION => u64::from(os_abi::SOCKET_ABI_VERSION),
        abi_syscall::SOCKET_OPEN => {
            let protocol = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::socket_service::syscall_open(protocol)
        }
        abi_syscall::SOCKET_BIND => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let address = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::socket_service::syscall_bind(handle, address)
        }
        abi_syscall::SOCKET_SEND_TO => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let address = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let payload = unsafe { saved_registers.add(REGISTER_RDX).read() };
            let length = unsafe { saved_registers.add(REGISTER_RCX).read() };
            crate::socket_service::syscall_send_to(handle, address, payload, length)
        }
        abi_syscall::SOCKET_RECEIVE_FROM => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let address = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let payload = unsafe { saved_registers.add(REGISTER_RDX).read() };
            let capacity = unsafe { saved_registers.add(REGISTER_RCX).read() };
            let actual_length = unsafe { saved_registers.add(REGISTER_R8).read() };
            crate::socket_service::syscall_receive_from(
                handle,
                address,
                payload,
                capacity,
                actual_length,
            )
        }
        abi_syscall::SOCKET_CLOSE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::socket_service::syscall_close(handle)
        }
        abi_syscall::DNS_GET_ABI_VERSION => u64::from(os_abi::DNS_ABI_VERSION),
        abi_syscall::DNS_RESOLVE => {
            let name = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let name_length = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let output = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::socket_service::syscall_dns_resolve(name, name_length, output)
        }
        abi_syscall::TCP_CONNECT => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let address = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::socket_service::syscall_tcp_connect(handle, address)
        }
        abi_syscall::TCP_SEND => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let payload = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let length = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::socket_service::syscall_tcp_send(handle, payload, length)
        }
        abi_syscall::TCP_RECEIVE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let payload = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let capacity = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::socket_service::syscall_tcp_receive(handle, payload, capacity)
        }
        abi_syscall::TLS_GET_ABI_VERSION => u64::from(os_abi::TLS_ABI_VERSION),
        abi_syscall::TLS_OPEN => {
            let profile = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::tls_service::syscall_open(profile)
        }
        abi_syscall::TLS_CONFIG_TRUST => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let trust = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let length = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::tls_service::syscall_config_trust(handle, trust, length)
        }
        abi_syscall::TLS_CONNECT => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let address = unsafe { saved_registers.add(REGISTER_RSI).read() };
            crate::tls_service::syscall_connect(handle, address)
        }
        abi_syscall::TLS_WRITE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let payload = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let length = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::tls_service::syscall_write(handle, payload, length)
        }
        abi_syscall::TLS_READ => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            let payload = unsafe { saved_registers.add(REGISTER_RSI).read() };
            let capacity = unsafe { saved_registers.add(REGISTER_RDX).read() };
            crate::tls_service::syscall_read(handle, payload, capacity)
        }
        abi_syscall::TLS_CLOSE => {
            let handle = unsafe { saved_registers.add(REGISTER_RDI).read() };
            crate::tls_service::syscall_close(handle)
        }
        abi_syscall::EXIT => {
            let status = unsafe { saved_registers.add(REGISTER_RDI).read() } as i64;
            crate::scheduler::exit_current_user_task(status)
        }
        _ => abi_error::NOT_IMPLEMENTED as u64,
    };
    unsafe {
        saved_registers.add(REGISTER_RAX).write_volatile(result);
    }
    0
}
