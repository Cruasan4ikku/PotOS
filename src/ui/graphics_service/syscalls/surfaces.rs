use alloc::vec::Vec;

use os_abi::{GraphicsIndexedUpload, error as abi_error};

use super::super::{
    MAX_DOCUMENT_NODES, MAX_SURFACE_HEIGHT, MAX_SURFACE_WIDTH, SERVICE, Surface, errno,
};

pub(crate) fn syscall_create_surface(width: u32, height: u32) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    if width == 0 || height == 0 || width > MAX_SURFACE_WIDTH || height > MAX_SURFACE_HEIGHT {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    let pixel_count = width as usize * height as usize;
    let mut pixels = Vec::new();
    if pixels.try_reserve_exact(pixel_count).is_err() {
        return errno(abi_error::NO_MEMORY);
    }
    pixels.resize(pixel_count, 0);

    let state = SERVICE.lock();
    let Some(slot) = state.surfaces.iter_mut().find(|slot| slot.is_none()) else {
        SERVICE.unlock();
        return errno(abi_error::TOO_MANY_OPEN_FILES);
    };
    let handle = state.next_handle;
    state.next_handle = state.next_handle.saturating_add(1);
    *slot = Some(Surface {
        process_id,
        handle,
        width,
        height,
        pixels,
        links: [0; MAX_DOCUMENT_NODES],
        link_count: 0,
        link_boxes: [(0, 0, 0, 0, 0); MAX_DOCUMENT_NODES],
    });
    SERVICE.unlock();
    handle
}

pub(crate) fn syscall_upload_surface(handle: u64, user_buffer: u64, length: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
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
    let expected = (surface.width as usize)
        .checked_mul(surface.height as usize)
        .and_then(|count| count.checked_mul(4));
    let Some(expected) = expected else {
        SERVICE.unlock();
        return errno(abi_error::INVALID_ARGUMENT);
    };
    let Ok(length) = usize::try_from(length) else {
        SERVICE.unlock();
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if length != expected {
        SERVICE.unlock();
        return errno(abi_error::INVALID_ARGUMENT);
    }

    let pixel_bytes = unsafe {
        core::slice::from_raw_parts_mut(surface.pixels.as_mut_ptr().cast::<u8>(), expected)
    };
    if crate::scheduler::copy_from_current_user(user_buffer, pixel_bytes).is_err() {
        SERVICE.unlock();
        return errno(abi_error::FAULT);
    }
    for pixel in &mut surface.pixels {
        *pixel = u32::from_le(*pixel);
    }
    SERVICE.unlock();
    length as u64
}

pub(crate) fn syscall_upload_indexed_surface(handle: u64, user_upload: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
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
    let mut upload = GraphicsIndexedUpload {
        pixels_ptr: 0,
        pixels_len: 0,
        palette_ptr: 0,
        palette_entries: 0,
    };
    let upload_bytes = unsafe {
        core::slice::from_raw_parts_mut(
            (&mut upload as *mut GraphicsIndexedUpload).cast::<u8>(),
            core::mem::size_of::<GraphicsIndexedUpload>(),
        )
    };
    if crate::scheduler::copy_from_current_user(user_upload, upload_bytes).is_err() {
        SERVICE.unlock();
        return errno(abi_error::FAULT);
    }
    let pixel_count = (surface.width as usize).checked_mul(surface.height as usize);
    let Some(pixel_count) = pixel_count else {
        SERVICE.unlock();
        return errno(abi_error::INVALID_ARGUMENT);
    };
    let Ok(pixel_length) = usize::try_from(upload.pixels_len) else {
        SERVICE.unlock();
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if pixel_length != pixel_count || upload.palette_entries != 256 {
        SERVICE.unlock();
        return errno(abi_error::INVALID_ARGUMENT);
    }

    let mut indices = Vec::new();
    if indices.try_reserve_exact(pixel_count).is_err() {
        SERVICE.unlock();
        return errno(abi_error::NO_MEMORY);
    }
    indices.resize(pixel_count, 0);
    if crate::scheduler::copy_from_current_user(upload.pixels_ptr, &mut indices).is_err() {
        SERVICE.unlock();
        return errno(abi_error::FAULT);
    }
    let mut palette = [0u32; 256];
    let palette_bytes = unsafe {
        core::slice::from_raw_parts_mut(
            palette.as_mut_ptr().cast::<u8>(),
            core::mem::size_of_val(&palette),
        )
    };
    if crate::scheduler::copy_from_current_user(upload.palette_ptr, palette_bytes).is_err() {
        SERVICE.unlock();
        return errno(abi_error::FAULT);
    }
    for (pixel, index) in surface.pixels.iter_mut().zip(indices) {
        *pixel = palette[index as usize];
    }
    SERVICE.unlock();
    pixel_length as u64
}

pub(crate) fn syscall_present_surface(handle: u64, x: u32, y: u32) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let state = SERVICE.lock();
    let Some(surface) = state
        .surfaces
        .iter()
        .flatten()
        .find(|surface| surface.handle == handle && surface.process_id == process_id)
    else {
        SERVICE.unlock();
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    let address = state.address;
    let framebuffer_width = state.width as usize;
    let framebuffer_height = state.height as usize;
    let pitch = state.pitch as usize;
    let x = x as usize;
    let y = y as usize;
    if address == 0 || x >= framebuffer_width || y >= framebuffer_height {
        SERVICE.unlock();
        return errno(abi_error::NO_DEVICE);
    }
    for row in 0..surface.height as usize {
        let destination_y = y + row;
        if destination_y >= framebuffer_height {
            break;
        }
        let copy_width = (surface.width as usize).min(framebuffer_width.saturating_sub(x));
        if copy_width == 0 {
            break;
        }
        unsafe {
            let destination = (address as *mut u8).add(destination_y * pitch + x * 4);
            for column in 0..copy_width {
                let color = surface.pixels[row * surface.width as usize + column];
                let red = ((color >> 16) & 0xFF) as u8;
                let green = ((color >> 8) & 0xFF) as u8;
                let blue = (color & 0xFF) as u8;
                let pixel = u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue);
                destination
                    .add(column * 4)
                    .cast::<u32>()
                    .write_volatile(pixel);
            }
        }
    }
    SERVICE.unlock();
    0
}

pub(crate) fn syscall_close_surface(handle: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let state = SERVICE.lock();
    let Some(slot) = state.surfaces.iter_mut().find(|slot| {
        slot.as_ref()
            .is_some_and(|surface| surface.handle == handle && surface.process_id == process_id)
    }) else {
        SERVICE.unlock();
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    *slot = None;
    SERVICE.unlock();
    0
}

pub(crate) fn close_process(process_id: u64) {
    let state = SERVICE.lock();
    for slot in &mut state.surfaces {
        if slot
            .as_ref()
            .is_some_and(|surface| surface.process_id == process_id)
        {
            *slot = None;
        }
    }
    SERVICE.unlock();
}
