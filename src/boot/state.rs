use core::sync::atomic::{AtomicU64, Ordering};

static KERNEL_HHDM_OFFSET: AtomicU64 = AtomicU64::new(0);

pub(crate) fn current_hhdm_offset() -> u64 {
    KERNEL_HHDM_OFFSET.load(Ordering::Acquire)
}

pub(super) fn set_current_hhdm_offset(offset: u64) {
    KERNEL_HHDM_OFFSET.store(offset, Ordering::Release);
}
