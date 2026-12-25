#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use hello_user::syscall::{Surface, graphics_info};
use os_abi::{
    DOCUMENT_ACTION_MEMORY, DOCUMENT_HEADING, DOCUMENT_LINK, GraphicsDocumentNode,
    syscall as abi_syscall,
};

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let info = match graphics_info() {
        Ok(info) if info.format == 1 && info.width >= 64 && info.height >= 64 => info,
        _ => exit(1),
    };
    let mut surface = match Surface::create(128, 128) {
        Ok(surface) => surface,
        Err(_) => exit(2),
    };
    if surface.fill_rect(0, 0, 32, 32, 0x00101E30).is_err() {
        exit(3);
    }
    if surface.fill_rect(4, 4, 24, 8, 0x0054D2BE).is_err() {
        exit(4);
    }
    if surface.draw_text(6, 7, 0x00101219, 1, b"AB").is_err() {
        exit(5);
    }
    let nodes = [
        GraphicsDocumentNode {
            kind: DOCUMENT_HEADING,
            action: 0,
            text_ptr: b"Ring3 Document".as_ptr() as u64,
            text_len: b"Ring3 Document".len() as u32,
        },
        GraphicsDocumentNode {
            kind: DOCUMENT_LINK,
            action: DOCUMENT_ACTION_MEMORY,
            text_ptr: b"Open Memory".as_ptr() as u64,
            text_len: b"Open Memory".len() as u32,
        },
    ];
    if surface.render_document(b"Graphics ABI", &nodes).is_err() {
        exit(7);
    }
    write(b"Ring 3: document rendered\r\n");
    match surface.document_hit_test(25, 112) {
        Ok(DOCUMENT_ACTION_MEMORY) => {}
        Ok(action) => {
            if action == 0 {
                write(b"Ring 3: document hit-test returned no link\r\n");
                exit(8);
            }
            write(b"Ring 3: document hit-test returned wrong action\r\n");
            exit(9);
        }
        Err(_) => {
            write(b"Ring 3: document hit-test syscall failed\r\n");
            exit(10);
        }
    }
    if surface.present(16, 16).is_err() {
        exit(6);
    }
    if surface.close().is_err() {
        exit(5);
    }
    write(b"Ring 3: graphics surface upload and present passed\r\n");
    let _ = info;
    exit(0)
}

fn write(message: &[u8]) {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::WRITE => result,
            in("rdi") message.as_ptr() as u64,
            in("rsi") message.len() as u64,
            options(nostack)
        );
    }
    if result as i64 != message.len() as i64 {
        exit(6);
    }
}

fn exit(status: u64) -> ! {
    unsafe {
        asm!(
            "int 0x80",
            in("rax") abi_syscall::EXIT,
            in("rdi") status,
            options(noreturn, nostack)
        );
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    exit(255)
}
