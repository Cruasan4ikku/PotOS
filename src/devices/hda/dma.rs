use os_kernel::memory::{self, FrameAllocator};

use super::*;

pub(super) fn allocate_dma_frames<const N: usize>(
    hhdm_offset: u64,
    supports_64_bit_dma: bool,
) -> Result<[DmaFrame; N], Error> {
    if N > MAX_DMA_FRAME_COUNT {
        return Err(Error::TooManyDmaFrames);
    }
    let result = memory::with_global_allocator(|allocator| {
        let mut frames = [DmaFrame::EMPTY; N];
        let mut allocated = 0;
        while allocated < frames.len() {
            let physical = match allocator.allocate_frame() {
                Ok(Some(physical)) => physical,
                Ok(None) => {
                    release_dma_frames_with_allocator(allocator, &frames[..allocated])?;
                    return Err(Error::OutOfMemory);
                }
                Err(error) => {
                    release_dma_frames_with_allocator(allocator, &frames[..allocated])?;
                    return Err(Error::Memory(error));
                }
            };
            let valid_dma_address = physical != 0
                && physical & (PAGE_SIZE - 1) == 0
                && (supports_64_bit_dma || physical <= u64::from(u32::MAX));
            let virtual_address = if valid_dma_address {
                hhdm_alias(hhdm_offset, physical)
            } else {
                Err(Error::InvalidDmaAddress)
            };
            let virtual_address = match virtual_address {
                Ok(address) => address,
                Err(error) => {
                    allocator
                        .release_frame(physical)
                        .map_err(|_| Error::DmaRollbackFailed)?;
                    release_dma_frames_with_allocator(allocator, &frames[..allocated])?;
                    return Err(error);
                }
            };
            frames[allocated] = DmaFrame {
                physical,
                virtual_address,
            };
            allocated += 1;
        }
        for frame in &frames {
            unsafe {
                ptr::write_bytes(frame.virtual_address as *mut u8, 0, PAGE_SIZE as usize);
            }
        }
        Ok(frames)
    })
    .map_err(|_| Error::AllocatorUnavailable)?;
    result
}

pub(super) fn release_dma_frames(frames: &[DmaFrame]) -> Result<(), Error> {
    let result = memory::with_global_allocator(|allocator| {
        release_dma_frames_with_allocator(allocator, frames)
    });
    result.map_err(|_| Error::AllocatorUnavailable)?
}

pub(super) fn release_dma_frames_with_allocator(
    allocator: &mut FrameAllocator<'_, '_>,
    frames: &[DmaFrame],
) -> Result<(), Error> {
    if frames.len() > MAX_DMA_FRAME_COUNT {
        return Err(Error::TooManyDmaFrames);
    }
    let mut physical_frames = [0; MAX_DMA_FRAME_COUNT];
    for (physical, frame) in physical_frames.iter_mut().zip(frames) {
        *physical = frame.physical;
    }
    allocator
        .release_frames(&physical_frames[..frames.len()])
        .map_err(|_| Error::DmaRollbackFailed)
}

pub(super) fn hhdm_alias(hhdm_offset: u64, physical_address: u64) -> Result<u64, Error> {
    let address = hhdm_offset
        .checked_add(physical_address)
        .ok_or(Error::InvalidDmaAddress)?;
    let upper = address >> 48;
    let sign = (address >> 47) & 1;
    if (sign == 0 && upper != 0) || (sign == 1 && upper != 0xFFFF) {
        return Err(Error::InvalidDmaAddress);
    }
    Ok(address)
}
