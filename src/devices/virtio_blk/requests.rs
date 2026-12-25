use core::ptr;
use core::sync::atomic::{Ordering, fence};

use super::{
    BlockRequestHeader, Error, REQUEST_SECTOR_SIZE, REQUEST_TIMEOUT_SPINS, VIRTIO_BLK_T_FLUSH,
    VIRTIO_BLK_T_IN, VIRTQ_DESC_F_NEXT, VIRTQ_DESC_F_WRITE, VirtioBlock, VirtqDescriptor,
    VirtqUsedElement, size_of,
};

impl VirtioBlock {
    pub fn flush(&mut self) -> Result<(), Error> {
        if !self.flush_supported {
            return Err(Error::FlushNotSupported);
        }

        let request_virtual = self.request_frame.virtual_address as *mut u8;
        unsafe {
            ptr::write_volatile(
                request_virtual.cast::<BlockRequestHeader>(),
                BlockRequestHeader {
                    request_type: VIRTIO_BLK_T_FLUSH,
                    reserved: 0,
                    sector: 0,
                },
            );
            ptr::write_volatile(
                request_virtual.add(size_of::<BlockRequestHeader>() + REQUEST_SECTOR_SIZE),
                0xFF,
            );
        }

        let descriptors = self.queue_frames[0].virtual_address as *mut VirtqDescriptor;
        unsafe {
            ptr::write_volatile(
                descriptors,
                VirtqDescriptor {
                    address: self.request_frame.physical,
                    length: size_of::<BlockRequestHeader>() as u32,
                    flags: VIRTQ_DESC_F_NEXT,
                    next: 1,
                },
            );
            ptr::write_volatile(
                descriptors.add(1),
                VirtqDescriptor {
                    address: self.request_frame.physical
                        + (size_of::<BlockRequestHeader>() + REQUEST_SECTOR_SIZE) as u64,
                    length: 1,
                    flags: VIRTQ_DESC_F_WRITE,
                    next: 0,
                },
            );
        }

        let available = self.queue_frames[1].virtual_address as *mut u8;
        let available_ring = unsafe { available.add(4).cast::<u16>() };
        let slot = usize::from(self.available_index % self.queue_size);
        unsafe {
            ptr::write_volatile(available_ring.add(slot), 0);
        }
        let next_available = self.available_index.wrapping_add(1);
        fence(Ordering::Release);
        unsafe {
            ptr::write_volatile(available.add(2).cast::<u16>(), next_available);
        }
        self.available_index = next_available;

        fence(Ordering::SeqCst);
        self.notify.write_u16(
            usize::from(self.queue_notify_offset) * self.notify_multiplier as usize,
            0,
        )?;

        let used = self.queue_frames[2].virtual_address as *mut u8;
        let used_index_pointer = unsafe { used.add(2).cast::<u16>() };
        let mut completed_index = self.used_index;
        for _ in 0..REQUEST_TIMEOUT_SPINS {
            let observed_index = unsafe { ptr::read_volatile(used_index_pointer) };
            if observed_index != self.used_index {
                completed_index = observed_index;
                break;
            }
            core::hint::spin_loop();
        }
        if completed_index == self.used_index {
            return Err(Error::RequestTimeout);
        }
        fence(Ordering::Acquire);
        if completed_index != self.used_index.wrapping_add(1) {
            return Err(Error::RequestChainCorrupted);
        }
        let used_ring = unsafe { used.add(4).cast::<VirtqUsedElement>() };
        let used_element = unsafe {
            ptr::read_volatile(used_ring.add(usize::from(self.used_index % self.queue_size)))
        };
        if used_element.id != 0 || used_element.length < 1 {
            return Err(Error::RequestChainCorrupted);
        }
        self.used_index = completed_index;

        let status = unsafe {
            ptr::read_volatile(
                request_virtual.add(size_of::<BlockRequestHeader>() + REQUEST_SECTOR_SIZE),
            )
        };
        if status != 0 {
            return Err(Error::RequestFailed(status));
        }
        Ok(())
    }

    #[cfg(feature = "qemu-virtio-blk-test")]
    pub fn self_test(&mut self) -> Result<(), Error> {
        if self.capacity_sectors == 0 {
            return Err(Error::CapacityUnavailable);
        }

        let sector = self.capacity_sectors - 1;
        let mut original = [0; REQUEST_SECTOR_SIZE];
        self.read_sector(sector, &mut original)?;

        let mut pattern = [0; REQUEST_SECTOR_SIZE];
        for (index, byte) in pattern.iter_mut().enumerate() {
            *byte = (index as u8).wrapping_mul(37).wrapping_add(0x5A);
        }

        let write_result = self.write_sector(sector, &pattern);
        let write_flush_result = self.flush();
        let mut observed = [0; REQUEST_SECTOR_SIZE];
        let read_result = self.read_sector(sector, &mut observed);
        let restore_result = self.write_sector(sector, &original);
        let restore_flush_result = self.flush();
        let mut restored = [0; REQUEST_SECTOR_SIZE];
        let verify_restore_result = self.read_sector(sector, &mut restored);

        restore_result?;
        restore_flush_result?;
        verify_restore_result?;
        if restored != original {
            return Err(Error::DataMismatch);
        }
        write_result?;
        write_flush_result?;
        read_result?;
        if observed != pattern {
            return Err(Error::DataMismatch);
        }
        Ok(())
    }

    pub(super) fn transfer_sector(
        &mut self,
        sector: u64,
        request_type: u32,
        data: &mut [u8; REQUEST_SECTOR_SIZE],
    ) -> Result<(), Error> {
        if sector >= self.capacity_sectors {
            return Err(Error::SectorOutOfRange);
        }
        let is_read = request_type == VIRTIO_BLK_T_IN;
        let request_virtual = self.request_frame.virtual_address as *mut u8;
        let request_header = BlockRequestHeader {
            request_type,
            reserved: 0,
            sector,
        };
        unsafe {
            ptr::write_volatile(request_virtual.cast::<BlockRequestHeader>(), request_header);
            if !is_read {
                ptr::copy_nonoverlapping(
                    data.as_ptr(),
                    request_virtual.add(size_of::<BlockRequestHeader>()),
                    REQUEST_SECTOR_SIZE,
                );
            }
            ptr::write_volatile(
                request_virtual.add(size_of::<BlockRequestHeader>() + REQUEST_SECTOR_SIZE),
                0xFF,
            );
        }

        let data_flags = VIRTQ_DESC_F_NEXT | if is_read { VIRTQ_DESC_F_WRITE } else { 0 };
        let descriptors = self.queue_frames[0].virtual_address as *mut VirtqDescriptor;
        unsafe {
            ptr::write_volatile(
                descriptors,
                VirtqDescriptor {
                    address: self.request_frame.physical,
                    length: size_of::<BlockRequestHeader>() as u32,
                    flags: VIRTQ_DESC_F_NEXT,
                    next: 1,
                },
            );
            ptr::write_volatile(
                descriptors.add(1),
                VirtqDescriptor {
                    address: self.request_frame.physical + size_of::<BlockRequestHeader>() as u64,
                    length: REQUEST_SECTOR_SIZE as u32,
                    flags: data_flags,
                    next: 2,
                },
            );
            ptr::write_volatile(
                descriptors.add(2),
                VirtqDescriptor {
                    address: self.request_frame.physical
                        + (size_of::<BlockRequestHeader>() + REQUEST_SECTOR_SIZE) as u64,
                    length: 1,
                    flags: VIRTQ_DESC_F_WRITE,
                    next: 0,
                },
            );
        }

        let available = self.queue_frames[1].virtual_address as *mut u8;
        let available_ring = unsafe { available.add(4).cast::<u16>() };
        let slot = usize::from(self.available_index % self.queue_size);
        unsafe {
            ptr::write_volatile(available_ring.add(slot), 0);
        }
        let next_available = self.available_index.wrapping_add(1);
        fence(Ordering::Release);
        unsafe {
            ptr::write_volatile(available.add(2).cast::<u16>(), next_available);
        }
        self.available_index = next_available;

        fence(Ordering::SeqCst);
        self.notify.write_u16(
            usize::from(self.queue_notify_offset) * self.notify_multiplier as usize,
            0,
        )?;

        let used = self.queue_frames[2].virtual_address as *mut u8;
        let used_index_pointer = unsafe { used.add(2).cast::<u16>() };
        let mut completed_index = self.used_index;
        for _ in 0..REQUEST_TIMEOUT_SPINS {
            let observed_index = unsafe { ptr::read_volatile(used_index_pointer) };
            if observed_index != self.used_index {
                completed_index = observed_index;
                break;
            }
            core::hint::spin_loop();
        }
        if completed_index == self.used_index {
            return Err(Error::RequestTimeout);
        }
        fence(Ordering::Acquire);
        if completed_index != self.used_index.wrapping_add(1) {
            return Err(Error::RequestChainCorrupted);
        }
        let used_ring = unsafe { used.add(4).cast::<VirtqUsedElement>() };
        let used_element = unsafe {
            ptr::read_volatile(used_ring.add(usize::from(self.used_index % self.queue_size)))
        };
        if used_element.id != 0
            || (is_read && used_element.length < (REQUEST_SECTOR_SIZE + 1) as u32)
            || (!is_read && used_element.length < 1)
        {
            return Err(Error::RequestChainCorrupted);
        }
        self.used_index = completed_index;

        let status = unsafe {
            ptr::read_volatile(
                request_virtual.add(size_of::<BlockRequestHeader>() + REQUEST_SECTOR_SIZE),
            )
        };
        if status != 0 {
            return Err(Error::RequestFailed(status));
        }
        if is_read {
            unsafe {
                ptr::copy_nonoverlapping(
                    request_virtual.add(size_of::<BlockRequestHeader>()),
                    data.as_mut_ptr(),
                    REQUEST_SECTOR_SIZE,
                );
            }
        }
        Ok(())
    }
}
