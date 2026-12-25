use core::ptr;

use super::*;

use super::codec::issue_codec_command;
use super::dma::allocate_dma_frames;
use super::dma::release_dma_frames;

pub(super) fn start_playback_ring(
    registers: &MmioRegion,
    command_frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    output_converter: u8,
    hhdm_offset: u64,
    supports_64_bit_dma: bool,
    input_streams: u8,
    output_streams: u8,
) -> Result<(), Error> {
    if output_streams == 0 {
        return Err(Error::NoOutputStreams);
    }
    if unsafe { (*PLAYBACK_SERVICE.0.get()).is_some() } {
        return Err(Error::PlaybackAlreadyStarted);
    }
    let stream_base = HDA_STREAMS_BASE
        .checked_add(usize::from(input_streams) * HDA_STREAM_DESCRIPTOR_SIZE)
        .ok_or(Error::InvalidMmioRegion)?;
    registers.pointer(stream_base, HDA_STREAM_DESCRIPTOR_SIZE)?;

    let dma_frames: [DmaFrame; MAX_DMA_FRAME_COUNT] =
        allocate_dma_frames(hhdm_offset, supports_64_bit_dma)?;
    let result = configure_and_start_playback_ring(
        registers,
        command_frames,
        corb_entries,
        rirb_entries,
        codec_address,
        output_converter,
        stream_base,
        &dma_frames,
    );
    if let Err(error) = result {
        let stop_result = stop_output_stream(registers, stream_base);
        if let Err(stop_error) = stop_result {
            return Err(stop_error);
        }
        release_dma_frames(&dma_frames)?;
        return Err(error);
    }

    unsafe {
        *PLAYBACK_SERVICE.0.get() = Some(PlaybackRing {
            registers: *registers,
            stream_base,
            dma_frames,
            last_completed_slot: None,
        });
    }
    Ok(())
}

pub(super) fn configure_and_start_playback_ring(
    registers: &MmioRegion,
    command_frames: &[DmaFrame; 2],
    corb_entries: usize,
    rirb_entries: usize,
    codec_address: u8,
    output_converter: u8,
    stream_base: usize,
    dma_frames: &[DmaFrame; MAX_DMA_FRAME_COUNT],
) -> Result<(), Error> {
    issue_codec_command(
        registers,
        command_frames,
        corb_entries,
        rirb_entries,
        codec_address,
        output_converter,
        HDA_CODEC_SET_STREAM_FORMAT,
        u32::from(HDA_STREAM_FORMAT_S16LE_STEREO_48KHZ),
    )?;
    issue_codec_command(
        registers,
        command_frames,
        corb_entries,
        rirb_entries,
        codec_address,
        output_converter,
        HDA_CODEC_SET_CHANNEL_STREAM_ID,
        HDA_STREAM_TAG << 4,
    )?;

    for (index, frame) in dma_frames[1..].iter().enumerate() {
        clear_pcm_buffer(*frame);
        let descriptor = BufferDescriptor {
            address: frame.physical,
            length: PCM_BUFFER_BYTES,
            flags: 1,
        };
        unsafe {
            ptr::write_volatile(
                (dma_frames[0].virtual_address as *mut BufferDescriptor).add(index),
                descriptor,
            );
        }
    }

    registers.write_u32(stream_base + HDA_STREAM_CONTROL, HDA_STREAM_RESET)?;
    if !wait_for_stream_control(registers, stream_base, HDA_STREAM_RESET, true)? {
        return Err(Error::StreamResetTimeout);
    }
    registers.write_u32(stream_base + HDA_STREAM_CONTROL, 0)?;
    if !wait_for_stream_control(registers, stream_base, HDA_STREAM_RESET, false)? {
        return Err(Error::StreamResetTimeout);
    }
    registers.write_u8(stream_base + HDA_STREAM_STATUS, u8::MAX)?;
    registers.write_u32(stream_base + HDA_STREAM_BUFFER_LENGTH, PCM_RING_BYTES)?;
    registers.write_u16(
        stream_base + HDA_STREAM_LAST_VALID_INDEX,
        (PCM_RING_BUFFER_COUNT - 1) as u16,
    )?;
    registers.write_u16(
        stream_base + HDA_STREAM_FORMAT,
        HDA_STREAM_FORMAT_S16LE_STEREO_48KHZ,
    )?;
    registers.write_u32(
        stream_base + HDA_STREAM_BDL_LOW,
        dma_frames[0].physical as u32,
    )?;
    registers.write_u32(
        stream_base + HDA_STREAM_BDL_HIGH,
        (dma_frames[0].physical >> 32) as u32,
    )?;

    let tagged_stream = HDA_STREAM_TAG << HDA_STREAM_TAG_SHIFT;
    registers.write_u32(
        stream_base + HDA_STREAM_CONTROL,
        tagged_stream | HDA_STREAM_RUN,
    )?;
    Ok(())
}

pub(super) fn stop_output_stream(registers: &MmioRegion, stream_base: usize) -> Result<(), Error> {
    registers.write_u32(
        stream_base + HDA_STREAM_CONTROL,
        HDA_STREAM_TAG << HDA_STREAM_TAG_SHIFT,
    )?;
    if !wait_for_stream_control(registers, stream_base, HDA_STREAM_RUN, false)? {
        return Err(Error::StreamStopTimeout);
    }
    registers.write_u8(stream_base + HDA_STREAM_STATUS, u8::MAX)?;
    Ok(())
}

pub(super) fn service_playback() -> Result<(), Error> {
    if crate::smp::current_cpu_index() != 0 {
        return Ok(());
    }

    let state = unsafe { &mut *PLAYBACK_SERVICE.0.get() };
    let Some(ring) = state.as_mut() else {
        return Ok(());
    };
    let ring_snapshot = *ring;
    let status = match ring.registers.read_u8(ring.stream_base + HDA_STREAM_STATUS) {
        Ok(status) => status,
        Err(error) => return stop_playback_after_fault(state, ring_snapshot, error),
    };
    if status & HDA_STREAM_STATUS_FIFO_ERROR != 0 {
        return stop_playback_after_fault(state, ring_snapshot, Error::StreamFifoError);
    }
    if status & HDA_STREAM_STATUS_DESCRIPTOR_ERROR != 0 {
        return stop_playback_after_fault(state, ring_snapshot, Error::StreamDescriptorError);
    }
    if status & HDA_STREAM_STATUS_BUFFER_COMPLETE == 0 {
        return Ok(());
    }
    if let Err(error) = ring.registers.write_u8(
        ring.stream_base + HDA_STREAM_STATUS,
        HDA_STREAM_STATUS_BUFFER_COMPLETE,
    ) {
        return stop_playback_after_fault(state, ring_snapshot, error);
    }

    let position = match ring
        .registers
        .read_u32(ring.stream_base + HDA_STREAM_POSITION)
    {
        Ok(position) => position % PCM_RING_BYTES,
        Err(error) => return stop_playback_after_fault(state, ring_snapshot, error),
    };
    let current_slot = position as usize / PCM_BUFFER_BYTES as usize;
    let completed_slot = (current_slot + PCM_RING_BUFFER_COUNT - 1) % PCM_RING_BUFFER_COUNT;
    if let Some(previous_slot) = ring.last_completed_slot {
        let delta =
            (completed_slot + PCM_RING_BUFFER_COUNT - previous_slot) % PCM_RING_BUFFER_COUNT;
        let slots_to_service = if delta == 0 {
            PCM_RING_BUFFER_COUNT
        } else {
            delta
        };
        for offset in 0..slots_to_service {
            let slot = (previous_slot + offset + 1) % PCM_RING_BUFFER_COUNT;
            if slot == current_slot {
                continue;
            }
            if slot == completed_slot {
                mix_pcm_buffer(ring.dma_frames[slot + 1]);
            } else {
                clear_pcm_buffer(ring.dma_frames[slot + 1]);
            }
        }
    } else {
        mix_pcm_buffer(ring.dma_frames[completed_slot + 1]);
    }
    ring.last_completed_slot = Some(completed_slot);
    Ok(())
}

pub(super) fn mix_pcm_buffer(frame: DmaFrame) {
    let samples = unsafe {
        core::slice::from_raw_parts_mut(
            frame.virtual_address as *mut i16,
            PCM_FRAMES_PER_BUFFER * 2,
        )
    };
    crate::audio_service::mix_period(samples);
}

pub(super) fn clear_pcm_buffer(frame: DmaFrame) {
    let samples = unsafe {
        core::slice::from_raw_parts_mut(
            frame.virtual_address as *mut i16,
            PCM_FRAMES_PER_BUFFER * 2,
        )
    };
    samples.fill(0);
}

pub(super) fn stop_playback_after_fault(
    state: &mut Option<PlaybackRing>,
    ring: PlaybackRing,
    error: Error,
) -> Result<(), Error> {
    stop_output_stream(&ring.registers, ring.stream_base)?;
    release_dma_frames(&ring.dma_frames)?;
    *state = None;
    crate::audio_service::set_device_available(false);
    Err(error)
}

pub(super) fn wait_for_stream_control(
    registers: &MmioRegion,
    stream_base: usize,
    mask: u32,
    asserted: bool,
) -> Result<bool, Error> {
    for _ in 0..DMA_CONTROL_TIMEOUT_SPINS {
        if (registers.read_u32(stream_base + HDA_STREAM_CONTROL)? & mask != 0) == asserted {
            return Ok(true);
        }
        core::hint::spin_loop();
    }
    Ok(false)
}
