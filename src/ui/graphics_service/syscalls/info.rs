use os_abi::{GraphicsInfo, error as abi_error};

use super::super::{FORMAT_XRGB8888, SERVICE, errno};

pub(crate) fn syscall_info(user_output: u64) -> u64 {
    let state = SERVICE.lock();
    if state.address == 0 {
        SERVICE.unlock();
        return errno(abi_error::NO_DEVICE);
    }
    let info = GraphicsInfo {
        width: state.width,
        height: state.height,
        pitch: state.pitch,
        format: FORMAT_XRGB8888,
    };
    let bytes = unsafe {
        core::slice::from_raw_parts(
            (&info as *const GraphicsInfo).cast::<u8>(),
            core::mem::size_of::<GraphicsInfo>(),
        )
    };
    let result = if crate::scheduler::copy_to_current_user(user_output, bytes).is_err() {
        errno(abi_error::FAULT)
    } else {
        0
    };
    SERVICE.unlock();
    result
}
