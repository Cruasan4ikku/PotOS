use os_abi::{GraphicsText, error as abi_error};

use super::super::{SERVICE, errno, render::draw_surface_text, render::fill_surface_rect};

pub(crate) fn syscall_fill_rect(
    handle: u64,
    packed_origin: u64,
    packed_size: u64,
    color: u32,
) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let x = (packed_origin & 0xFFFF_FFFF) as u32;
    let y = (packed_origin >> 32) as u32;
    let width = (packed_size & 0xFFFF_FFFF) as u32;
    let height = (packed_size >> 32) as u32;
    if width == 0 || height == 0 {
        return errno(abi_error::INVALID_ARGUMENT);
    }

    let state = SERVICE.lock();
    let Some(surface) = state
        .surfaces
        .iter_mut()
        .flatten()
        .find(|surface| surface.handle == handle && surface.process_id == process_id)
    else {
        SERVICE.unlock();
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    fill_surface_rect(surface, x, y, width, height, color);
    SERVICE.unlock();
    0
}

pub(crate) fn syscall_draw_text(handle: u64, user_text: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let mut text = GraphicsText::default();
    let text_bytes = unsafe {
        core::slice::from_raw_parts_mut(
            (&mut text as *mut GraphicsText).cast::<u8>(),
            core::mem::size_of::<GraphicsText>(),
        )
    };
    if crate::scheduler::copy_from_current_user(user_text, text_bytes).is_err() {
        return errno(abi_error::FAULT);
    }
    if text.text_len == 0 || text.text_len > 256 || text.scale == 0 || text.scale > 8 {
        return errno(abi_error::INVALID_ARGUMENT);
    }

    let mut bytes = [0u8; 256];
    if crate::scheduler::copy_from_current_user(text.text_ptr, &mut bytes[..text.text_len as usize])
        .is_err()
    {
        return errno(abi_error::FAULT);
    }

    let state = SERVICE.lock();
    let Some(surface) = state
        .surfaces
        .iter_mut()
        .flatten()
        .find(|surface| surface.handle == handle && surface.process_id == process_id)
    else {
        SERVICE.unlock();
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    draw_surface_text(
        surface,
        text.x,
        text.y,
        text.color,
        text.scale as usize,
        &bytes[..text.text_len as usize],
    );
    SERVICE.unlock();
    text.text_len as u64
}
