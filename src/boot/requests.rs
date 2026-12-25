use limine::BaseRevision;
use limine::request::{
    FramebufferRequest, HhdmRequest, MemoryMapRequest, ModuleRequest, MpRequest, RequestsEndMarker,
    RequestsStartMarker, RsdpRequest,
};
use os_kernel::initramfs;

#[used]
#[unsafe(link_section = ".requests_start_marker")]
static REQUESTS_START_MARKER: RequestsStartMarker = RequestsStartMarker::new();

#[used]
#[unsafe(link_section = ".requests")]
pub(super) static BASE_REVISION: BaseRevision = BaseRevision::new();

#[used]
#[unsafe(link_section = ".requests")]
pub(super) static MEMORY_MAP_REQUEST: MemoryMapRequest = MemoryMapRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
pub(super) static HHDM_REQUEST: HhdmRequest = HhdmRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
pub(super) static MODULE_REQUEST: ModuleRequest = ModuleRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
pub(crate) static FRAMEBUFFER_REQUEST: FramebufferRequest = FramebufferRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
pub(crate) static RSDP_REQUEST: RsdpRequest = RsdpRequest::new();

#[used]
#[unsafe(link_section = ".requests")]
pub(super) static MP_REQUEST: MpRequest = MpRequest::new();

#[used]
#[unsafe(link_section = ".requests_end_marker")]
static REQUESTS_END_MARKER: RequestsEndMarker = RequestsEndMarker::new();

pub(super) enum BootModuleError {
    MissingModule,
    InvalidModule,
}

pub(super) fn initramfs_from_limine() -> Result<&'static [u8], BootModuleError> {
    let response = MODULE_REQUEST
        .get_response()
        .ok_or(BootModuleError::MissingModule)?;
    let modules = response.modules();
    if modules.len() != 1 {
        return Err(BootModuleError::InvalidModule);
    }

    let module = modules[0];
    let size = usize::try_from(module.size()).map_err(|_| BootModuleError::InvalidModule)?;
    let address = module.addr();
    if size == 0 || size > initramfs::MAX_ARCHIVE_SIZE || address.is_null() {
        return Err(BootModuleError::InvalidModule);
    }
    let archive = unsafe { core::slice::from_raw_parts(address, size) };
    Ok(archive)
}
