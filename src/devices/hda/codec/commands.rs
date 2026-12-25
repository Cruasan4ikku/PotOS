use core::ptr;
use core::sync::atomic::{Ordering, fence};

use super::super::*;

pub(super) fn setup_codec_rings(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
) -> Result<(usize, usize), Error> {
    let (corb_size, corb_entries) = choose_ring_size(registers, HDA_CORB_SIZE)?;
    let (rirb_size, rirb_entries) = choose_ring_size(registers, HDA_RIRB_SIZE)?;

    registers.write_u8(HDA_CORB_CONTROL, 0)?;
    registers.write_u8(HDA_RIRB_CONTROL, 0)?;
    registers.write_u8(HDA_CORB_SIZE, corb_size)?;
    registers.write_u8(HDA_RIRB_SIZE, rirb_size)?;
    registers.write_u16(HDA_CORB_READ_POINTER, HDA_RING_POINTER_RESET)?;
    registers.write_u16(HDA_CORB_READ_POINTER, 0)?;
    registers.write_u16(HDA_CORB_WRITE_POINTER, 0)?;
    registers.write_u16(HDA_RIRB_WRITE_POINTER, HDA_RING_POINTER_RESET)?;
    registers.write_u16(HDA_RIRB_WRITE_POINTER, 0)?;

    registers.write_u32(HDA_CORB_BASE_LOW, frames[0].physical as u32)?;
    registers.write_u32(HDA_CORB_BASE_HIGH, (frames[0].physical >> 32) as u32)?;
    registers.write_u32(HDA_RIRB_BASE_LOW, frames[1].physical as u32)?;
    registers.write_u32(HDA_RIRB_BASE_HIGH, (frames[1].physical >> 32) as u32)?;
    registers.write_u16(HDA_RIRB_RESPONSE_COUNT, u16::from(u8::MAX))?;
    registers.write_u8(HDA_RIRB_STATUS, u8::MAX)?;

    registers.write_u8(HDA_RIRB_CONTROL, HDA_RIRB_DMA_ENABLE)?;
    registers.write_u8(HDA_CORB_CONTROL, HDA_CORB_RUN)?;
    if !wait_for_dma_state(registers, HDA_RIRB_CONTROL, HDA_RIRB_DMA_ENABLE, true)?
        || !wait_for_dma_state(registers, HDA_CORB_CONTROL, HDA_CORB_RUN, true)?
    {
        return Err(Error::DmaStartTimeout);
    }
    Ok((corb_entries, rirb_entries))
}

pub(super) fn choose_ring_size(
    registers: &MmioRegion,
    offset: usize,
) -> Result<(u8, usize), Error> {
    let capabilities = registers.read_u8(offset)?;
    if capabilities & HDA_RING_CAPACITY_256 != 0 {
        Ok((HDA_RING_SIZE_256, 256))
    } else if capabilities & HDA_RING_CAPACITY_16 != 0 {
        Ok((HDA_RING_SIZE_16, 16))
    } else if capabilities & HDA_RING_CAPACITY_2 != 0 {
        Ok((HDA_RING_SIZE_2, 2))
    } else {
        Err(Error::CorbRirbUnsupported)
    }
}

pub fn issue_codec_command(
    registers: &MmioRegion,
    frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    node_id: u8,
    verb: u32,
    payload: u32,
) -> Result<u32, Error> {
    let response_pointer =
        usize::from(registers.read_u16(HDA_RIRB_WRITE_POINTER)? & HDA_RING_INDEX_MASK);
    let expected_response_pointer = (response_pointer + 1) % rirb_entries;
    let write_pointer =
        usize::from(registers.read_u16(HDA_CORB_WRITE_POINTER)? & HDA_RING_INDEX_MASK);
    let read_pointer =
        usize::from(registers.read_u16(HDA_CORB_READ_POINTER)? & HDA_RING_INDEX_MASK);
    let next_write_pointer = (write_pointer + 1) % corb_entries;
    if next_write_pointer == read_pointer {
        return Err(Error::CodecCommandQueueFull);
    }

    let command =
        (u32::from(codec_address) << 28) | (u32::from(node_id) << 20) | (verb << 8) | payload;
    let corb = frames[0].virtual_address as *mut u32;
    unsafe {
        ptr::write_volatile(corb.add(next_write_pointer), command);
    }
    fence(Ordering::Release);
    registers.write_u16(HDA_CORB_WRITE_POINTER, next_write_pointer as u16)?;

    for _ in 0..CODEC_COMMAND_TIMEOUT_SPINS {
        let observed_pointer =
            usize::from(registers.read_u16(HDA_RIRB_WRITE_POINTER)? & HDA_RING_INDEX_MASK);
        if observed_pointer == expected_response_pointer {
            fence(Ordering::Acquire);
            let response_entry = frames[1].virtual_address as *const u32;
            let response = unsafe { ptr::read_volatile(response_entry.add(observed_pointer * 2)) };
            let response_extended =
                unsafe { ptr::read_volatile(response_entry.add(observed_pointer * 2 + 1)) };
            registers.write_u8(HDA_RIRB_STATUS, u8::MAX)?;
            if response_extended & 0x0F != u32::from(codec_address) {
                return Err(Error::CodecResponseMismatch);
            }
            return Ok(response);
        }
        core::hint::spin_loop();
    }
    Err(Error::CodecCommandTimeout)
}

pub(super) fn wait_for_dma_state(
    registers: &MmioRegion,
    control_offset: usize,
    mask: u8,
    running: bool,
) -> Result<bool, Error> {
    for _ in 0..DMA_CONTROL_TIMEOUT_SPINS {
        if (registers.read_u8(control_offset)? & mask != 0) == running {
            return Ok(true);
        }
        core::hint::spin_loop();
    }
    Ok(false)
}

pub(super) fn stop_codec_rings(registers: &MmioRegion) -> Result<(), Error> {
    registers.write_u8(HDA_CORB_CONTROL, 0)?;
    registers.write_u8(HDA_RIRB_CONTROL, 0)?;
    if wait_for_dma_state(registers, HDA_CORB_CONTROL, HDA_CORB_RUN, false)?
        && wait_for_dma_state(registers, HDA_RIRB_CONTROL, HDA_RIRB_DMA_ENABLE, false)?
    {
        Ok(())
    } else {
        Err(Error::DmaStopTimeout)
    }
}
