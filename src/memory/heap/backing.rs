use crate::memory::{FrameAllocator, PAGE_SIZE};
use crate::paging::{self, PageFlags, PageTableManager};

use super::{Error, HEAP_CAPACITY, MAX_MAPPED_BATCH_PAGES};

pub fn map_growth(
    allocator: &mut FrameAllocator<'static, 'static>,
    hhdm_offset: u64,
    base: *mut u8,
    old_size: usize,
    new_size: usize,
) -> Result<(), Error> {
    if base.is_null()
        || old_size % PAGE_SIZE as usize != 0
        || new_size % PAGE_SIZE as usize != 0
        || new_size <= old_size
        || new_size > HEAP_CAPACITY
    {
        return Err(Error::InvalidBackingMemory);
    }
    let mut manager = PageTableManager::new(allocator, hhdm_offset).map_err(Error::Paging)?;
    map_heap_pages(&mut manager, base as u64, old_size, new_size)
}

pub(super) fn map_heap_pages(
    manager: &mut PageTableManager<'_, 'static, 'static>,
    base: u64,
    start_size: usize,
    end_size: usize,
) -> Result<(), Error> {
    let (virtual_addresses, page_count) = heap_page_addresses(base, start_size, end_size)?;
    for address in &virtual_addresses[..page_count] {
        if manager
            .translate(*address)
            .map_err(Error::Paging)?
            .is_some()
        {
            return Err(Error::Paging(paging::Error::AlreadyMapped));
        }
    }

    let mut mapped_frames = [0; MAX_MAPPED_BATCH_PAGES];
    let mut mapped_count = 0;
    for (page_index, virtual_address) in virtual_addresses[..page_count].iter().copied().enumerate()
    {
        let frame = match manager.allocate_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                rollback_heap_pages(manager, &virtual_addresses, &mapped_frames, mapped_count)?;
                return Err(Error::OutOfMemory);
            }
            Err(error) => {
                rollback_heap_pages(manager, &virtual_addresses, &mapped_frames, mapped_count)?;
                return Err(Error::MemoryMap(error));
            }
        };
        if let Err(error) = manager.map_page(virtual_address, frame, PageFlags::Writable) {
            let frame_release_failed = manager.release_frame(frame).is_err();
            let rollback_failed =
                rollback_heap_pages(manager, &virtual_addresses, &mapped_frames, mapped_count)
                    .is_err();
            if frame_release_failed || rollback_failed {
                return Err(Error::RollbackFailed);
            }
            return Err(Error::Paging(error));
        }
        mapped_frames[page_index] = frame;
        mapped_count += 1;
    }
    Ok(())
}

fn heap_page_addresses(
    base: u64,
    start_size: usize,
    end_size: usize,
) -> Result<([u64; MAX_MAPPED_BATCH_PAGES], usize), Error> {
    if start_size % PAGE_SIZE as usize != 0
        || end_size % PAGE_SIZE as usize != 0
        || end_size <= start_size
    {
        return Err(Error::InvalidBackingMemory);
    }
    let page_count = (end_size - start_size) / PAGE_SIZE as usize;
    if page_count > MAX_MAPPED_BATCH_PAGES {
        return Err(Error::InvalidBackingMemory);
    }
    let start_offset = u64::try_from(start_size).map_err(|_| Error::InvalidBackingMemory)?;
    let mut virtual_addresses = [0; MAX_MAPPED_BATCH_PAGES];
    for page_index in 0..page_count {
        let page_offset = (page_index as u64)
            .checked_mul(PAGE_SIZE)
            .and_then(|offset| start_offset.checked_add(offset))
            .ok_or(Error::InvalidBackingMemory)?;
        let virtual_address = base
            .checked_add(page_offset)
            .ok_or(Error::InvalidBackingMemory)?;
        if virtual_address & (PAGE_SIZE - 1) != 0 {
            return Err(Error::InvalidBackingMemory);
        }
        virtual_addresses[page_index] = virtual_address;
    }
    Ok((virtual_addresses, page_count))
}

fn rollback_heap_pages(
    manager: &mut PageTableManager<'_, 'static, 'static>,
    virtual_addresses: &[u64; MAX_MAPPED_BATCH_PAGES],
    mapped_frames: &[u64; MAX_MAPPED_BATCH_PAGES],
    mapped_count: usize,
) -> Result<(), Error> {
    for page_index in (0..mapped_count).rev() {
        if manager
            .unmap_page(virtual_addresses[page_index])
            .map_err(|_| Error::RollbackFailed)?
            != Some(mapped_frames[page_index])
        {
            return Err(Error::RollbackFailed);
        }
        manager
            .release_frame(mapped_frames[page_index])
            .map_err(|_| Error::RollbackFailed)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heap_page_addresses_are_checked_before_mapping() {
        let base = 0x1000_0000;
        let (addresses, count) =
            heap_page_addresses(base, PAGE_SIZE as usize, 3 * PAGE_SIZE as usize).unwrap();
        assert_eq!(count, 2);
        assert_eq!(
            &addresses[..count],
            &[base + PAGE_SIZE, base + 2 * PAGE_SIZE]
        );

        let last_page = u64::MAX & !(PAGE_SIZE - 1);
        assert_eq!(
            heap_page_addresses(last_page, 0, 2 * PAGE_SIZE as usize),
            Err(Error::InvalidBackingMemory)
        );
    }
}
