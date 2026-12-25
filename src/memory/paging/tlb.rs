use core::arch::asm;
use core::sync::atomic::{AtomicUsize, Ordering};

const CR4_PAGE_GLOBAL: u64 = 1 << 7;
static TLB_SHOOTDOWN_HANDLER: AtomicUsize = AtomicUsize::new(0);

pub fn set_tlb_shootdown_handler(handler: fn(u64, bool)) {
    TLB_SHOOTDOWN_HANDLER.store(handler as usize, Ordering::Release);
}

pub fn invalidate_translation(virtual_address: u64) {
    flush_translation(virtual_address);
}

pub fn invalidate_all_translations() {
    #[cfg(not(test))]
    flush_all_translations();
}

pub fn invalidate_local_translation(virtual_address: u64) {
    unsafe {
        asm!(
            "invlpg [{}]",
            in(reg) virtual_address,
            options(nostack, preserves_flags)
        );
    }
}

pub fn invalidate_local_all() {
    flush_local_all_translations();
}

fn request_remote_shootdown(address: u64, full: bool) {
    let handler = TLB_SHOOTDOWN_HANDLER.load(Ordering::Acquire);
    if handler != 0 {
        let handler: fn(u64, bool) = unsafe { core::mem::transmute(handler) };
        handler(address, full);
    }
}

pub(super) fn flush_translation(virtual_address: u64) {
    invalidate_local_translation(virtual_address);
    request_remote_shootdown(virtual_address, false);
}

pub(super) fn flush_all_translations() {
    flush_local_all_translations();
    request_remote_shootdown(0, true);
}

fn flush_local_all_translations() {
    let cr3: u64;
    let cr4: u64;
    unsafe {
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
        if cr4 & CR4_PAGE_GLOBAL != 0 {
            asm!(
                "mov cr4, {}",
                in(reg) cr4 & !CR4_PAGE_GLOBAL,
                options(nomem, nostack, preserves_flags)
            );
            asm!(
                "mov cr4, {}",
                in(reg) cr4,
                options(nomem, nostack, preserves_flags)
            );
        } else {
            asm!("mov cr3, {}", in(reg) cr3, options(nomem, nostack, preserves_flags));
        }
    }
}
