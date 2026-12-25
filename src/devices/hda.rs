use core::cell::UnsafeCell;
use core::ptr;

use os_kernel::memory::{MemoryMapError, PAGE_SIZE};
use os_kernel::paging;
use os_kernel::pci;

const PCI_COMMAND_OFFSET: u8 = 0x04;
const PCI_COMMAND_MEMORY_SPACE: u16 = 1 << 1;
const PCI_COMMAND_BUS_MASTER: u16 = 1 << 2;
const PCI_BAR0_OFFSET: u8 = 0x10;
const PCI_BAR_IO_SPACE: u32 = 1;
const PCI_BAR_MEMORY_TYPE_MASK: u32 = 0x06;
const PCI_BAR_MEMORY_64_BIT: u32 = 0x04;
const PCI_BAR_ADDRESS_MASK: u32 = 0xFFFF_FFF0;
const HDA_REGISTER_SPACE: u32 = PAGE_SIZE as u32;
const HDA_GCAP_OFFSET: usize = 0x00;
const HDA_GCTL_OFFSET: usize = 0x08;
const HDA_STATESTS_OFFSET: usize = 0x0E;
const HDA_GCTL_RESET: u32 = 1;
const RESET_TIMEOUT_SPINS: usize = 10_000_000;
const HDA_CORB_BASE_LOW: usize = 0x40;
const HDA_CORB_BASE_HIGH: usize = 0x44;
const HDA_CORB_WRITE_POINTER: usize = 0x48;
const HDA_CORB_READ_POINTER: usize = 0x4A;
const HDA_CORB_CONTROL: usize = 0x4C;
const HDA_CORB_SIZE: usize = 0x4E;
const HDA_RIRB_BASE_LOW: usize = 0x50;
const HDA_RIRB_BASE_HIGH: usize = 0x54;
const HDA_RIRB_WRITE_POINTER: usize = 0x58;
const HDA_RIRB_RESPONSE_COUNT: usize = 0x5A;
const HDA_RIRB_CONTROL: usize = 0x5C;
const HDA_RIRB_STATUS: usize = 0x5D;
const HDA_RIRB_SIZE: usize = 0x5E;
const HDA_CORB_RUN: u8 = 1 << 1;
const HDA_RIRB_DMA_ENABLE: u8 = 1 << 1;
const HDA_RING_POINTER_RESET: u16 = 1 << 15;
const HDA_RING_INDEX_MASK: u16 = 0x00FF;
const HDA_RING_SIZE_2: u8 = 0;
const HDA_RING_SIZE_16: u8 = 1;
const HDA_RING_SIZE_256: u8 = 2;
const HDA_RING_CAPACITY_2: u8 = 1 << 4;
const HDA_RING_CAPACITY_16: u8 = 1 << 5;
const HDA_RING_CAPACITY_256: u8 = 1 << 6;
const HDA_CODEC_GET_PARAMETER: u32 = 0xF00;
const HDA_PARAMETER_VENDOR_ID: u8 = 0;
const HDA_PARAMETER_NODE_COUNT: u8 = 0x04;
const HDA_PARAMETER_FUNCTION_TYPE: u8 = 0x05;
const HDA_PARAMETER_WIDGET_CAPABILITIES: u8 = 0x09;
const HDA_PARAMETER_PIN_CAPABILITIES: u8 = 0x0C;
const HDA_PARAMETER_CONNECTION_LIST_LENGTH: u8 = 0x0E;
const HDA_CODEC_GET_CONNECTION_LIST: u32 = 0xF02;
const HDA_CODEC_GET_PIN_WIDGET_CONTROL: u32 = 0xF07;
const HDA_CODEC_GET_DEFAULT_CONFIGURATION: u32 = 0xF1C;
const HDA_CODEC_SET_CONNECTION_SELECT: u32 = 0x701;
const HDA_CODEC_SET_POWER_STATE: u32 = 0x705;
const HDA_CODEC_SET_PIN_WIDGET_CONTROL: u32 = 0x707;
const HDA_CODEC_SET_CHANNEL_STREAM_ID: u32 = 0x706;
const HDA_CODEC_SET_STREAM_FORMAT: u32 = 0x200;
const HDA_CODEC_OUTPUT_ENABLE: u32 = 1 << 6;
const HDA_PIN_CAP_OUTPUT: u32 = 1 << 4;
const HDA_WIDGET_CAP_POWER: u32 = 1 << 10;
const HDA_WIDGET_CAP_CONNECTION_LIST: u32 = 1 << 8;
const HDA_WIDGET_TYPE_SHIFT: u32 = 20;
const HDA_WIDGET_TYPE_MASK: u32 = 0x0F << HDA_WIDGET_TYPE_SHIFT;
const HDA_WIDGET_AUDIO_OUTPUT: u8 = 0;
const HDA_WIDGET_AUDIO_SELECTOR: u8 = 3;
const HDA_WIDGET_PIN: u8 = 4;
const HDA_FUNCTION_GROUP_AUDIO: u32 = 1;
const HDA_NODE_ID_COUNT: usize = 128;
const HDA_STREAMS_BASE: usize = 0x80;
const HDA_STREAM_DESCRIPTOR_SIZE: usize = 0x20;
const HDA_STREAM_CONTROL: usize = 0x00;
const HDA_STREAM_POSITION: usize = 0x04;
const HDA_STREAM_STATUS: usize = 0x03;
const HDA_STREAM_BUFFER_LENGTH: usize = 0x08;
const HDA_STREAM_LAST_VALID_INDEX: usize = 0x0C;
const HDA_STREAM_FORMAT: usize = 0x12;
const HDA_STREAM_BDL_LOW: usize = 0x18;
const HDA_STREAM_BDL_HIGH: usize = 0x1C;
const HDA_STREAM_RESET: u32 = 1;
const HDA_STREAM_RUN: u32 = 1 << 1;
const HDA_STREAM_TAG_SHIFT: u32 = 20;
const HDA_STREAM_TAG: u32 = 1;
const HDA_STREAM_STATUS_BUFFER_COMPLETE: u8 = 1 << 2;
const HDA_STREAM_STATUS_FIFO_ERROR: u8 = 1 << 3;
const HDA_STREAM_STATUS_DESCRIPTOR_ERROR: u8 = 1 << 4;
const HDA_STREAM_FORMAT_S16LE_STEREO_48KHZ: u16 = 0x0011;
const PCM_BUFFER_BYTES: u32 = PAGE_SIZE as u32;
const PCM_FRAMES_PER_BUFFER: usize = PAGE_SIZE as usize / 4;
const PCM_RING_BUFFER_COUNT: usize = 4;
const MAX_DMA_FRAME_COUNT: usize = PCM_RING_BUFFER_COUNT + 1;
const PCM_RING_BYTES: u32 = PCM_BUFFER_BYTES * PCM_RING_BUFFER_COUNT as u32;
const DMA_CONTROL_TIMEOUT_SPINS: usize = 500_000;
const CODEC_COMMAND_TIMEOUT_SPINS: usize = 500_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Pci(pci::Error),
    Paging(paging::Error),
    Memory(MemoryMapError),
    AllocatorUnavailable,
    OutOfMemory,
    MultipleControllers,
    InvalidBar,
    InvalidDmaAddress,
    DmaRollbackFailed,
    InvalidMmioRegion,
    MmioMapRollbackFailed,
    ResetTimeout,
    NoOutputStreams,
    CorbRirbUnsupported,
    DmaStartTimeout,
    DmaStopTimeout,
    CodecCommandTimeout,
    CodecCommandQueueFull,
    CodecResponseMismatch,
    InvalidCodecNodeRange,
    NoAudioFunctionGroup,
    InvalidConnectionList,
    NoOutputRoute,
    StreamResetTimeout,
    StreamStopTimeout,
    StreamFifoError,
    StreamDescriptorError,
    TooManyDmaFrames,
    PlaybackAlreadyStarted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ControllerInfo {
    pub codec_mask: u16,
    pub output_streams: u8,
    pub codec: Option<CodecInfo>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CodecInfo {
    pub vendor_id: u32,
    pub audio_function_group: u8,
    pub output_pin: u8,
    pub output_converter: u8,
    pub route_nodes: u8,
    pub playback_ring_started: bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BufferDescriptor {
    address: u64,
    length: u32,
    flags: u32,
}

#[derive(Clone, Copy)]
struct DmaFrame {
    physical: u64,
    virtual_address: u64,
}

#[derive(Clone, Copy)]
struct PlaybackRing {
    registers: MmioRegion,
    stream_base: usize,
    dma_frames: [DmaFrame; MAX_DMA_FRAME_COUNT],
    last_completed_slot: Option<usize>,
}

struct PlaybackServiceState(UnsafeCell<Option<PlaybackRing>>);

// The ring is initialized before AP schedulers start and serviced only on the BSP.
unsafe impl Sync for PlaybackServiceState {}

#[path = "hda/codec.rs"]
mod codec;
#[path = "hda/dma.rs"]
mod dma;
#[path = "hda/platform.rs"]
mod platform;
#[path = "hda/playback.rs"]
mod playback;
static PLAYBACK_SERVICE: PlaybackServiceState = PlaybackServiceState(UnsafeCell::new(None));

impl DmaFrame {
    const EMPTY: Self = Self {
        physical: 0,
        virtual_address: 0,
    };
}

#[derive(Clone, Copy)]
struct MmioRegion {
    base: usize,
    length: usize,
}

impl MmioRegion {
    fn pointer(&self, offset: usize, length: usize) -> Result<*mut u8, Error> {
        let end = offset.checked_add(length).ok_or(Error::InvalidMmioRegion)?;
        if end > self.length {
            return Err(Error::InvalidMmioRegion);
        }
        self.base
            .checked_add(offset)
            .map(|address| address as *mut u8)
            .ok_or(Error::InvalidMmioRegion)
    }

    fn read_u16(&self, offset: usize) -> Result<u16, Error> {
        let pointer = self.pointer(offset, core::mem::size_of::<u16>())?;
        if pointer as usize & (core::mem::align_of::<u16>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        Ok(unsafe { ptr::read_volatile(pointer.cast::<u16>()) })
    }

    fn read_u8(&self, offset: usize) -> Result<u8, Error> {
        let pointer = self.pointer(offset, core::mem::size_of::<u8>())?;
        Ok(unsafe { ptr::read_volatile(pointer) })
    }

    fn read_u32(&self, offset: usize) -> Result<u32, Error> {
        let pointer = self.pointer(offset, core::mem::size_of::<u32>())?;
        if pointer as usize & (core::mem::align_of::<u32>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        Ok(unsafe { ptr::read_volatile(pointer.cast::<u32>()) })
    }

    fn write_u32(&self, offset: usize, value: u32) -> Result<(), Error> {
        let pointer = self.pointer(offset, core::mem::size_of::<u32>())?;
        if pointer as usize & (core::mem::align_of::<u32>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        unsafe {
            ptr::write_volatile(pointer.cast::<u32>(), value);
        }
        Ok(())
    }

    fn write_u16(&self, offset: usize, value: u16) -> Result<(), Error> {
        let pointer = self.pointer(offset, core::mem::size_of::<u16>())?;
        if pointer as usize & (core::mem::align_of::<u16>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        unsafe {
            ptr::write_volatile(pointer.cast::<u16>(), value);
        }
        Ok(())
    }

    fn write_u8(&self, offset: usize, value: u8) -> Result<(), Error> {
        let pointer = self.pointer(offset, core::mem::size_of::<u8>())?;
        unsafe {
            ptr::write_volatile(pointer, value);
        }
        Ok(())
    }
}

pub fn initialize(hhdm_offset: u64) -> Result<Option<ControllerInfo>, Error> {
    let Some(device) = platform::find_controller()? else {
        return Ok(None);
    };

    platform::enable_pci_bus_master(device.address);
    let physical = platform::read_bar_base(device.address, 0)?;
    let registers = platform::map_mmio_region(physical, HDA_REGISTER_SPACE, hhdm_offset)?;
    let capabilities = registers.read_u16(HDA_GCAP_OFFSET)?;
    let input_streams = ((capabilities >> 8) & 0x0F) as u8;
    let output_streams = ((capabilities >> 12) & 0x0F) as u8;
    if output_streams == 0 {
        return Err(Error::NoOutputStreams);
    }

    let control = registers.read_u32(HDA_GCTL_OFFSET)?;
    registers.write_u32(HDA_GCTL_OFFSET, control & !HDA_GCTL_RESET)?;
    if !platform::wait_for_reset_state(&registers, false)? {
        return Err(Error::ResetTimeout);
    }
    platform::delay_after_reset();

    registers.write_u32(HDA_GCTL_OFFSET, control | HDA_GCTL_RESET)?;
    if !platform::wait_for_reset_state(&registers, true)? {
        return Err(Error::ResetTimeout);
    }
    platform::delay_after_reset();

    let codec_mask = registers.read_u16(HDA_STATESTS_OFFSET)?;
    let codec = match codec::first_codec(codec_mask) {
        Some(codec_address) => Some(codec::discover_and_configure_codec(
            &registers,
            hhdm_offset,
            codec_address,
            capabilities & 1 != 0,
            input_streams,
            output_streams,
        )?),
        None => None,
    };
    Ok(Some(ControllerInfo {
        codec_mask,
        output_streams,
        codec,
    }))
}

pub fn service_playback() -> Result<(), Error> {
    playback::service_playback()
}
