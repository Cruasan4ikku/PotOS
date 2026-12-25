#![no_std]
#![no_main]

extern crate alloc;

use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
use core::fmt::Write as _;
use core::panic::PanicInfo;
use os_kernel::acpi;
use os_kernel::address_space;
use os_kernel::elf;
use os_kernel::initramfs;
use os_kernel::memory::{self, MemoryMapError};
use os_kernel::paging;

mod arch;
#[path = "devices/audio_service.rs"]
mod audio_service;
mod boot;
#[path = "ui/framebuffer.rs"]
mod framebuffer;
#[path = "storage/fs_service.rs"]
mod fs_service;
#[path = "ui/graphics_service.rs"]
mod graphics_service;
#[path = "devices/hda.rs"]
mod hda;
#[path = "input/input_service.rs"]
mod input_service;
#[path = "input/keyboard.rs"]
mod keyboard;
#[path = "input/mouse.rs"]
mod mouse;
#[path = "network/network_runtime.rs"]
mod network_runtime;
#[path = "boot/platform.rs"]
mod platform;
#[path = "devices/power.rs"]
mod power;
#[path = "process/scheduler.rs"]
mod scheduler;
#[path = "security/secure_rng.rs"]
mod secure_rng;
#[path = "devices/serial.rs"]
mod serial;
#[path = "ui/shell/mod.rs"]
mod shell;
#[path = "arch/smp.rs"]
mod smp;
#[path = "network/socket_service.rs"]
mod socket_service;
#[path = "security/tls_service.rs"]
mod tls_service;
#[path = "process/user_program.rs"]
mod user_program;
#[path = "devices/virtio_blk.rs"]
mod virtio_blk;
#[path = "devices/virtio_net.rs"]
mod virtio_net;

pub(crate) use boot::current_hhdm_offset;
pub(crate) use boot::{FRAMEBUFFER_REQUEST, RSDP_REQUEST};
pub(crate) use platform::{
    report_fat16_error, report_hda_error, report_network_runtime_error, report_virtio_blk_error,
    verify_and_zero_frame,
};
pub(crate) use user_program::{
    DEFAULT_USER_PROGRAM_PATH, UserProgramError, launch_user_program_from_fat16,
    launch_user_program_with_args,
};

pub(crate) fn report_user_program_error(error: UserProgramError) {
    user_program::report_user_program_error(error);
}

const BOOT_MESSAGE: &str = "\r\nPotOS/0.3.0: kernel booted via Limine\r\n";

struct KernelGlobalAllocator;

unsafe impl GlobalAlloc for KernelGlobalAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        os_kernel::heap::KERNEL_HEAP.allocate(layout)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe {
            os_kernel::heap::KERNEL_HEAP.deallocate(pointer, layout);
        }
    }
}

#[global_allocator]
static GLOBAL_ALLOCATOR: KernelGlobalAllocator = KernelGlobalAllocator;

unsafe extern "C" {
    static __kernel_text_start: u8;
    static __kernel_rodata_start: u8;
    static __kernel_data_start: u8;
    static __kernel_data_end: u8;
}

#[unsafe(no_mangle)]
unsafe extern "C" fn kmain() -> ! {
    unsafe {
        asm!("cli", options(nomem, nostack));
    }
    serial::initialize();
    arch::x86_64::initialize_fpu_on_current_cpu();
    if arch::x86_64::initialize_descriptor_tables(0).is_err() {
        serial::write_str("GDT/TSS: BSP descriptor-table initialization failed\r\n");
        halt();
    }
    serial::write_str("GDT/TSS: BSP tables loaded and verified\r\n");
    arch::x86_64::initialize_exceptions();
    let mut rng_probe = [0; 32];
    match secure_rng::fill_bytes(&mut rng_probe) {
        Ok(()) => serial::write_str("Secure RNG: RDRAND 32-byte probe passed\r\n"),
        Err(secure_rng::Error::Unsupported) => {
            serial::write_str("Secure RNG: RDRAND unsupported\r\n")
        }
        Err(secure_rng::Error::RetriesExhausted) => {
            serial::write_str("Secure RNG: RDRAND retries exhausted\r\n")
        }
    }

    if !boot::base_revision_supported() {
        serial::write_str("PotOS/0.3.0: unsupported Limine base revision\r\n");
        halt();
    }

    serial::write_str(BOOT_MESSAGE);
    boot::start()
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    let mut output = serial::writer();
    let _ = writeln!(output, "PotOS/0.3.0: kernel panic: {info}");
    halt()
}

fn halt() -> ! {
    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
