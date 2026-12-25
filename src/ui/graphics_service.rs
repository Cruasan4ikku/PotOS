use alloc::vec::Vec;
use core::arch::asm;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

#[path = "graphics_service/documents.rs"]
mod documents;
#[path = "graphics_service/render.rs"]
mod render;
#[path = "graphics_service/syscalls.rs"]
mod syscalls;
#[cfg(test)]
use documents::document_hit_test;
pub(crate) use documents::{syscall_document_hit_test, syscall_document_render};
#[cfg(test)]
use render::{draw_surface_text, fill_surface_rect};
pub(crate) use syscalls::{
    close_process, syscall_close_surface, syscall_create_surface, syscall_draw_text,
    syscall_fill_rect, syscall_info, syscall_present_surface, syscall_upload_indexed_surface,
    syscall_upload_surface,
};

const MAX_SURFACE_WIDTH: u32 = 800;
const MAX_SURFACE_HEIGHT: u32 = 600;
const MAX_SURFACE_HANDLES: usize = 4;
const FORMAT_XRGB8888: u32 = 1;
const MAX_DOCUMENT_NODES: usize = 32;
const MAX_DOCUMENT_TEXT: usize = 256;

struct Surface {
    process_id: u64,
    handle: u64,
    width: u32,
    height: u32,
    pixels: Vec<u32>,
    links: [u32; MAX_DOCUMENT_NODES],
    link_count: usize,
    link_boxes: [(u32, u32, u32, u32, u32); MAX_DOCUMENT_NODES],
}

impl Surface {
    const EMPTY: Option<Self> = None;
}

struct State {
    address: u64,
    width: u32,
    height: u32,
    pitch: u32,
    next_handle: u64,
    surfaces: [Option<Surface>; MAX_SURFACE_HANDLES],
}

impl State {
    const fn new() -> Self {
        Self {
            address: 0,
            width: 0,
            height: 0,
            pitch: 0,
            next_handle: 1,
            surfaces: [const { Surface::EMPTY }; MAX_SURFACE_HANDLES],
        }
    }
}

struct Service {
    locked: AtomicBool,
    restore_interrupts: AtomicBool,
    state: UnsafeCell<State>,
}

unsafe impl Sync for Service {}

impl Service {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            restore_interrupts: AtomicBool::new(false),
            state: UnsafeCell::new(State::new()),
        }
    }

    fn lock(&self) -> &'static mut State {
        let interrupts_enabled = disable_interrupts();
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        self.restore_interrupts
            .store(interrupts_enabled, Ordering::Relaxed);
        unsafe { &mut *self.state.get() }
    }

    fn unlock(&self) {
        let interrupts_enabled = self.restore_interrupts.swap(false, Ordering::Relaxed);
        self.locked.store(false, Ordering::Release);
        restore_interrupts(interrupts_enabled);
    }
}

static SERVICE: Service = Service::new();

fn errno(code: i64) -> u64 {
    code as u64
}

fn disable_interrupts() -> bool {
    let flags: u64;
    unsafe {
        asm!("pushfq", "pop {}", "cli", out(reg) flags, options(nomem));
    }
    flags & (1 << 9) != 0
}

fn restore_interrupts(enabled: bool) {
    if enabled {
        unsafe {
            asm!("sti", options(nomem, nostack));
        }
    }
}

pub(crate) fn initialize(address: u64, width: u32, height: u32, pitch: u32) {
    let state = SERVICE.lock();
    state.address = address;
    state.width = width;
    state.height = height;
    state.pitch = pitch;
    SERVICE.unlock();
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::{
        MAX_DOCUMENT_NODES, Surface, document_hit_test, draw_surface_text, fill_surface_rect,
    };

    #[test]
    fn surface_rect_clips_to_surface_bounds() {
        let mut surface = Surface {
            process_id: 1,
            handle: 1,
            width: 4,
            height: 3,
            pixels: vec![0; 12],
            links: [0; MAX_DOCUMENT_NODES],
            link_count: 0,
            link_boxes: [(0, 0, 0, 0, 0); MAX_DOCUMENT_NODES],
        };
        fill_surface_rect(&mut surface, 2, 1, 10, 10, 0x00_54_D2_BE);
        assert_eq!(
            surface.pixels,
            vec![
                0,
                0,
                0,
                0,
                0,
                0,
                0x00_54_D2_BE,
                0x00_54_D2_BE,
                0,
                0,
                0x00_54_D2_BE,
                0x00_54_D2_BE
            ]
        );
    }

    #[test]
    fn surface_text_draws_scaled_ascii() {
        let mut surface = Surface {
            process_id: 1,
            handle: 1,
            width: 16,
            height: 16,
            pixels: vec![0; 256],
            links: [0; MAX_DOCUMENT_NODES],
            link_count: 0,
            link_boxes: [(0, 0, 0, 0, 0); MAX_DOCUMENT_NODES],
        };
        draw_surface_text(&mut surface, 0, 0, 0x00_FF_FF_FF, 2, b"A");
        assert_ne!(
            surface
                .pixels
                .iter()
                .copied()
                .filter(|pixel| *pixel != 0)
                .count(),
            0
        );
    }

    #[test]
    fn document_hit_test_returns_link_action_only_inside_box() {
        let mut surface = Surface {
            process_id: 1,
            handle: 1,
            width: 64,
            height: 64,
            pixels: vec![0; 4096],
            links: [0; MAX_DOCUMENT_NODES],
            link_count: 1,
            link_boxes: [(20, 109, 24, 20, 2); MAX_DOCUMENT_NODES],
        };
        assert_eq!(document_hit_test(&surface, 25, 112), 2);
        assert_eq!(document_hit_test(&surface, 10, 112), 0);
        surface.link_count = 0;
        assert_eq!(document_hit_test(&surface, 25, 112), 0);
    }
}
