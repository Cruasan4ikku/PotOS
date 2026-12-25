use core::ptr;

use os_kernel::memory::{MemoryMapError, PAGE_SIZE};
use os_kernel::paging;
use os_kernel::pci;

#[path = "virtio_blk/platform.rs"]
mod platform;
#[path = "virtio_blk/requests.rs"]
mod requests;

const QUEUE_SIZE: usize = 8;
const REQUEST_SECTOR_SIZE: usize = 512;
const REQUEST_TIMEOUT_SPINS: usize = 100_000_000;
const VIRTIO_STATUS_ACKNOWLEDGE: u8 = 1;
const VIRTIO_STATUS_DRIVER: u8 = 2;
const VIRTIO_STATUS_DRIVER_OK: u8 = 4;
const VIRTIO_STATUS_FEATURES_OK: u8 = 8;
const VIRTIO_FEATURE_VERSION_1: u32 = 1;
const VIRTIO_BLK_FEATURE_READ_ONLY: u32 = 1 << 5;
const VIRTIO_BLK_FEATURE_FLUSH: u32 = 1 << 9;
const VIRTIO_BLK_T_IN: u32 = 0;
const VIRTIO_BLK_T_OUT: u32 = 1;
const VIRTIO_BLK_T_FLUSH: u32 = 4;
const VIRTQ_DESC_F_NEXT: u16 = 1;
const VIRTQ_DESC_F_WRITE: u16 = 2;
const DEVICE_STATUS_OFFSET: usize = 20;
const DEVICE_FEATURE_SELECT_OFFSET: usize = 0;
const DEVICE_FEATURE_OFFSET: usize = 4;
const DRIVER_FEATURE_SELECT_OFFSET: usize = 8;
const DRIVER_FEATURE_OFFSET: usize = 12;
const QUEUE_SELECT_OFFSET: usize = 22;
const QUEUE_SIZE_OFFSET: usize = 24;
const QUEUE_ENABLE_OFFSET: usize = 28;
const QUEUE_NOTIFY_OFFSET: usize = 30;
const QUEUE_DESC_OFFSET: usize = 32;
const QUEUE_DRIVER_OFFSET: usize = 40;
const QUEUE_DEVICE_OFFSET: usize = 48;
const DEVICE_CONFIG_GENERATION_OFFSET: usize = 21;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Pci(pci::Error),
    Paging(paging::Error),
    Memory(MemoryMapError),
    AllocatorUnavailable,
    OutOfMemory,
    MultipleDevices,
    InvalidBar,
    InvalidMmioRegion,
    MmioMapRollbackFailed,
    DmaRollbackFailed,
    DmaAddressInvalid,
    DeviceResetTimeout,
    FeatureNotSupported,
    FeatureNegotiationFailed,
    InvalidQueue,
    QueueEnableFailed,
    CapacityUnavailable,
    RequestTimeout,
    RequestChainCorrupted,
    RequestFailed(u8),
    ReadOnly,
    FlushNotSupported,
    SectorOutOfRange,
    #[cfg(feature = "qemu-virtio-blk-test")]
    DataMismatch,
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

    fn read_u8(&self, offset: usize) -> Result<u8, Error> {
        let pointer = self.pointer(offset, size_of::<u8>())?;
        Ok(unsafe { ptr::read_volatile(pointer) })
    }

    fn read_u16(&self, offset: usize) -> Result<u16, Error> {
        let pointer = self.pointer(offset, size_of::<u16>())?;
        if pointer as usize & (core::mem::align_of::<u16>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        Ok(unsafe { ptr::read_volatile(pointer.cast::<u16>()) })
    }

    fn read_u32(&self, offset: usize) -> Result<u32, Error> {
        let pointer = self.pointer(offset, size_of::<u32>())?;
        if pointer as usize & (core::mem::align_of::<u32>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        Ok(unsafe { ptr::read_volatile(pointer.cast::<u32>()) })
    }

    fn read_u64(&self, offset: usize) -> Result<u64, Error> {
        let pointer = self.pointer(offset, size_of::<u64>())?;
        if pointer as usize & (core::mem::align_of::<u64>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        Ok(unsafe { ptr::read_volatile(pointer.cast::<u64>()) })
    }

    fn write_u8(&self, offset: usize, value: u8) -> Result<(), Error> {
        let pointer = self.pointer(offset, size_of::<u8>())?;
        unsafe {
            ptr::write_volatile(pointer, value);
        }
        Ok(())
    }

    fn write_u16(&self, offset: usize, value: u16) -> Result<(), Error> {
        let pointer = self.pointer(offset, size_of::<u16>())?;
        if pointer as usize & (core::mem::align_of::<u16>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        unsafe {
            ptr::write_volatile(pointer.cast::<u16>(), value);
        }
        Ok(())
    }

    fn write_u32(&self, offset: usize, value: u32) -> Result<(), Error> {
        let pointer = self.pointer(offset, size_of::<u32>())?;
        if pointer as usize & (core::mem::align_of::<u32>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        unsafe {
            ptr::write_volatile(pointer.cast::<u32>(), value);
        }
        Ok(())
    }

    fn write_u64(&self, offset: usize, value: u64) -> Result<(), Error> {
        let pointer = self.pointer(offset, size_of::<u64>())?;
        if pointer as usize & (core::mem::align_of::<u64>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        unsafe {
            ptr::write_volatile(pointer.cast::<u64>(), value);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct DmaFrame {
    physical: u64,
    virtual_address: u64,
}

impl DmaFrame {
    const EMPTY: Self = Self {
        physical: 0,
        virtual_address: 0,
    };
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtqDescriptor {
    address: u64,
    length: u32,
    flags: u16,
    next: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct VirtqUsedElement {
    id: u32,
    length: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BlockRequestHeader {
    request_type: u32,
    reserved: u32,
    sector: u64,
}

pub struct VirtioBlock {
    common: MmioRegion,
    notify: MmioRegion,
    device_config: MmioRegion,
    queue_size: u16,
    queue_notify_offset: u16,
    notify_multiplier: u32,
    queue_frames: [DmaFrame; 3],
    request_frame: DmaFrame,
    capacity_sectors: u64,
    read_only: bool,
    flush_supported: bool,
    available_index: u16,
    used_index: u16,
}

impl VirtioBlock {
    pub fn capacity_sectors(&self) -> u64 {
        self.capacity_sectors
    }

    pub fn read_only(&self) -> bool {
        self.read_only
    }

    pub fn read_sector(
        &mut self,
        sector: u64,
        output: &mut [u8; REQUEST_SECTOR_SIZE],
    ) -> Result<(), Error> {
        self.transfer_sector(sector, VIRTIO_BLK_T_IN, output)
    }

    #[allow(dead_code)]
    pub fn write_sector(
        &mut self,
        sector: u64,
        input: &[u8; REQUEST_SECTOR_SIZE],
    ) -> Result<(), Error> {
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        let mut data = *input;
        self.transfer_sector(sector, VIRTIO_BLK_T_OUT, &mut data)
    }

    fn configure(&mut self, hhdm_offset: u64) -> Result<(), Error> {
        self.common.write_u8(DEVICE_STATUS_OFFSET, 0)?;
        for _ in 0..REQUEST_TIMEOUT_SPINS {
            if self.common.read_u8(DEVICE_STATUS_OFFSET)? == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        if self.common.read_u8(DEVICE_STATUS_OFFSET)? != 0 {
            return Err(Error::DeviceResetTimeout);
        }

        self.common
            .write_u8(DEVICE_STATUS_OFFSET, VIRTIO_STATUS_ACKNOWLEDGE)?;
        self.common.write_u8(
            DEVICE_STATUS_OFFSET,
            VIRTIO_STATUS_ACKNOWLEDGE | VIRTIO_STATUS_DRIVER,
        )?;

        self.common.write_u32(DEVICE_FEATURE_SELECT_OFFSET, 0)?;
        let device_features_low = self.common.read_u32(DEVICE_FEATURE_OFFSET)?;
        self.common.write_u32(DEVICE_FEATURE_SELECT_OFFSET, 1)?;
        let device_features_high = self.common.read_u32(DEVICE_FEATURE_OFFSET)?;
        if device_features_high & VIRTIO_FEATURE_VERSION_1 == 0 {
            return Err(Error::FeatureNotSupported);
        }
        self.read_only = device_features_low & VIRTIO_BLK_FEATURE_READ_ONLY != 0;
        self.flush_supported = device_features_low & VIRTIO_BLK_FEATURE_FLUSH != 0;

        self.common.write_u32(DRIVER_FEATURE_SELECT_OFFSET, 0)?;
        self.common.write_u32(
            DRIVER_FEATURE_OFFSET,
            if self.flush_supported {
                VIRTIO_BLK_FEATURE_FLUSH
            } else {
                0
            },
        )?;
        self.common.write_u32(DRIVER_FEATURE_SELECT_OFFSET, 1)?;
        self.common
            .write_u32(DRIVER_FEATURE_OFFSET, VIRTIO_FEATURE_VERSION_1)?;
        self.common.write_u8(
            DEVICE_STATUS_OFFSET,
            VIRTIO_STATUS_ACKNOWLEDGE | VIRTIO_STATUS_DRIVER | VIRTIO_STATUS_FEATURES_OK,
        )?;
        if self.common.read_u8(DEVICE_STATUS_OFFSET)? & VIRTIO_STATUS_FEATURES_OK == 0 {
            return Err(Error::FeatureNegotiationFailed);
        }

        self.allocate_queue_frames(hhdm_offset)?;
        self.setup_queue()?;
        self.read_capacity()?;
        self.common.write_u8(
            DEVICE_STATUS_OFFSET,
            VIRTIO_STATUS_ACKNOWLEDGE
                | VIRTIO_STATUS_DRIVER
                | VIRTIO_STATUS_FEATURES_OK
                | VIRTIO_STATUS_DRIVER_OK,
        )?;
        Ok(())
    }

    fn allocate_queue_frames(&mut self, hhdm_offset: u64) -> Result<(), Error> {
        let frames = platform::allocate_dma_frames(hhdm_offset)?;
        self.queue_frames.copy_from_slice(&frames[..3]);
        self.request_frame = frames[3];
        Ok(())
    }

    fn setup_queue(&mut self) -> Result<(), Error> {
        self.common.write_u16(QUEUE_SELECT_OFFSET, 0)?;
        let maximum_queue_size = self.common.read_u16(QUEUE_SIZE_OFFSET)?;
        if usize::from(maximum_queue_size) < QUEUE_SIZE {
            return Err(Error::InvalidQueue);
        }
        self.queue_size = QUEUE_SIZE as u16;
        self.common.write_u16(QUEUE_SIZE_OFFSET, self.queue_size)?;

        for frame in &self.queue_frames {
            unsafe {
                ptr::write_bytes(frame.virtual_address as *mut u8, 0, PAGE_SIZE as usize);
            }
        }
        unsafe {
            ptr::write_bytes(
                self.request_frame.virtual_address as *mut u8,
                0,
                PAGE_SIZE as usize,
            );
        }

        self.common
            .write_u64(QUEUE_DESC_OFFSET, self.queue_frames[0].physical)?;
        self.common
            .write_u64(QUEUE_DRIVER_OFFSET, self.queue_frames[1].physical)?;
        self.common
            .write_u64(QUEUE_DEVICE_OFFSET, self.queue_frames[2].physical)?;
        self.queue_notify_offset = self.common.read_u16(QUEUE_NOTIFY_OFFSET)?;
        let notify_offset = usize::from(self.queue_notify_offset)
            .checked_mul(self.notify_multiplier as usize)
            .ok_or(Error::InvalidMmioRegion)?;
        self.notify.pointer(notify_offset, size_of::<u16>())?;

        self.common.write_u16(QUEUE_ENABLE_OFFSET, 1)?;
        if self.common.read_u16(QUEUE_ENABLE_OFFSET)? != 1 {
            return Err(Error::QueueEnableFailed);
        }
        Ok(())
    }

    fn read_capacity(&mut self) -> Result<(), Error> {
        for _ in 0..8 {
            let generation_before = self.common.read_u8(DEVICE_CONFIG_GENERATION_OFFSET)?;
            let capacity = self.device_config.read_u64(0)?;
            let generation_after = self.common.read_u8(DEVICE_CONFIG_GENERATION_OFFSET)?;
            if generation_before == generation_after && capacity != 0 {
                self.capacity_sectors = capacity;
                return Ok(());
            }
        }
        Err(Error::CapacityUnavailable)
    }
}

impl os_kernel::fat16::BlockDevice for VirtioBlock {
    type Error = Error;

    fn sector_count(&self) -> u64 {
        self.capacity_sectors
    }

    fn read_sector(&mut self, sector: u64, output: &mut [u8; 512]) -> Result<(), Self::Error> {
        VirtioBlock::read_sector(self, sector, output)
    }

    fn write_sector(&mut self, sector: u64, input: &[u8; 512]) -> Result<(), Self::Error> {
        VirtioBlock::write_sector(self, sector, input)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        VirtioBlock::flush(self)
    }
}

pub fn initialize(hhdm_offset: u64) -> Result<Option<VirtioBlock>, Error> {
    platform::initialize(hhdm_offset)
}

fn size_of<T>() -> usize {
    core::mem::size_of::<T>()
}
