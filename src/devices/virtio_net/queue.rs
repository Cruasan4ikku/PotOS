use core::mem::size_of;
use core::ptr;
use core::sync::atomic::{Ordering, fence};

use super::{
    DmaFrame, Error, MmioRegion, PAGE_SIZE, QUEUE_DESC_OFFSET, QUEUE_DEVICE_OFFSET,
    QUEUE_DRIVER_OFFSET, QUEUE_ENABLE_OFFSET, QUEUE_NOTIFY_OFFSET, QUEUE_SELECT_OFFSET, QUEUE_SIZE,
    QUEUE_SIZE_OFFSET,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct VirtqDescriptor {
    pub(super) address: u64,
    pub(super) length: u32,
    pub(super) flags: u16,
    pub(super) next: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(super) struct VirtqUsedElement {
    pub(super) id: u32,
    pub(super) length: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)]
pub(super) struct VirtioNetHeader {
    pub(super) flags: u8,
    pub(super) gso_type: u8,
    pub(super) header_length: u16,
    pub(super) gso_size: u16,
    pub(super) checksum_start: u16,
    pub(super) checksum_offset: u16,
    pub(super) num_buffers: u16,
}

#[allow(dead_code)]
impl VirtioNetHeader {
    pub(super) const EMPTY: Self = Self {
        flags: 0,
        gso_type: 0,
        header_length: 0,
        gso_size: 0,
        checksum_start: 0,
        checksum_offset: 0,
        num_buffers: 0,
    };
}

pub(super) struct VirtQueue {
    pub(super) frames: [DmaFrame; 3],
    pub(super) index: u16,
    pub(super) size: u16,
    pub(super) notify_offset: u16,
    pub(super) available_index: u16,
    #[allow(dead_code)]
    pub(super) used_index: u16,
}

impl VirtQueue {
    pub(super) fn setup(
        common: MmioRegion,
        notify: MmioRegion,
        queue_index: u16,
        frames: [DmaFrame; 3],
        notify_multiplier: u32,
    ) -> Result<Self, Error> {
        common.write_u16(QUEUE_SELECT_OFFSET, queue_index)?;
        if usize::from(common.read_u16(QUEUE_SIZE_OFFSET)?) < QUEUE_SIZE {
            return Err(Error::InvalidQueue);
        }
        let size = QUEUE_SIZE as u16;
        common.write_u16(QUEUE_SIZE_OFFSET, size)?;
        for frame in &frames {
            unsafe {
                ptr::write_bytes(frame.virtual_address as *mut u8, 0, PAGE_SIZE as usize);
            }
        }
        common.write_u64(QUEUE_DESC_OFFSET, frames[0].physical)?;
        common.write_u64(QUEUE_DRIVER_OFFSET, frames[1].physical)?;
        common.write_u64(QUEUE_DEVICE_OFFSET, frames[2].physical)?;
        let notify_offset = common.read_u16(QUEUE_NOTIFY_OFFSET)?;
        let byte_offset = usize::from(notify_offset)
            .checked_mul(notify_multiplier as usize)
            .ok_or(Error::InvalidMmioRegion)?;
        notify.pointer(byte_offset, size_of::<u16>())?;
        common.write_u16(QUEUE_ENABLE_OFFSET, 1)?;
        if common.read_u16(QUEUE_ENABLE_OFFSET)? != 1 {
            return Err(Error::QueueEnableFailed);
        }
        Ok(Self {
            frames,
            index: queue_index,
            size,
            notify_offset,
            available_index: 0,
            used_index: 0,
        })
    }

    pub(super) fn add_available(&mut self, descriptor_index: u16) {
        let available = self.frames[1].virtual_address as *mut u8;
        let available_ring = unsafe { available.add(4).cast::<u16>() };
        let slot = usize::from(self.available_index % self.size);
        unsafe {
            ptr::write_volatile(available_ring.add(slot), descriptor_index);
        }
        self.available_index = self.available_index.wrapping_add(1);
        fence(Ordering::Release);
        unsafe {
            ptr::write_volatile(available.add(2).cast::<u16>(), self.available_index);
        }
    }

    #[allow(dead_code)]
    pub(super) fn used_index_pointer(&self) -> *mut u16 {
        let used = self.frames[2].virtual_address as *mut u8;
        unsafe { used.add(2).cast::<u16>() }
    }

    #[allow(dead_code)]
    pub(super) fn read_used_element(&self, index: u16) -> VirtqUsedElement {
        let used = self.frames[2].virtual_address as *mut u8;
        let used_ring = unsafe { used.add(4).cast::<VirtqUsedElement>() };
        unsafe { ptr::read_volatile(used_ring.add(usize::from(index % self.size))) }
    }

    pub(super) fn notify(
        &self,
        notify_region: MmioRegion,
        notify_multiplier: u32,
    ) -> Result<(), Error> {
        let offset = usize::from(self.notify_offset)
            .checked_mul(notify_multiplier as usize)
            .ok_or(Error::InvalidMmioRegion)?;
        fence(Ordering::SeqCst);
        notify_region.write_u16(offset, self.index)
    }
}
