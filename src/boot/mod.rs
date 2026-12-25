mod devices;
mod guarded;
mod heap;
mod processes;
mod requests;
mod self_tests;
mod startup;
mod state;

use os_kernel::memory;

use crate::smp;

#[derive(Clone, Copy)]
pub(super) struct KernelBootstrapContext {
    hhdm_offset: u64,
    summary: memory::MemorySummary,
    smp_status: Option<smp::Status>,
}

pub(crate) use requests::{FRAMEBUFFER_REQUEST, RSDP_REQUEST};
pub(crate) use state::current_hhdm_offset;

pub(crate) fn base_revision_supported() -> bool {
    requests::BASE_REVISION.is_supported()
}

pub(crate) fn start() -> ! {
    startup::run()
}
