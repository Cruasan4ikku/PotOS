use crate::memory::PAGE_SIZE;
use crate::paging::{self, PagePermissions};

use super::{
    ADDRESS_MASK, AddressSpace, ENTRY_HUGE, ENTRY_NO_EXECUTE, ENTRY_PRESENT, ENTRY_USER,
    ENTRY_WRITABLE, Error, page_indexes, physical_to_virtual, read_entry,
    validate_canonical_address, validate_user_range,
};

impl AddressSpace {
    pub fn translate(&self, virtual_address: u64) -> Result<Option<u64>, Error> {
        validate_canonical_address(virtual_address)?;
        let indexes = page_indexes(virtual_address);
        let mut table_frame = self.root_frame;

        for (level, index) in indexes.iter().enumerate() {
            let entry = read_entry(self.hhdm_offset, table_frame, *index)?;
            if entry & ENTRY_PRESENT == 0 {
                return Ok(None);
            }
            if level == 3 {
                return Ok(Some(
                    (entry & ADDRESS_MASK) | (virtual_address & (PAGE_SIZE - 1)),
                ));
            }
            if entry & ENTRY_HUGE != 0 {
                return Err(Error::Paging(paging::Error::HugePageConflict));
            }
            table_frame = entry & ADDRESS_MASK;
        }
        Ok(None)
    }

    pub fn permissions_at(&self, virtual_address: u64) -> Result<Option<PagePermissions>, Error> {
        validate_canonical_address(virtual_address)?;
        let indexes = page_indexes(virtual_address);
        let mut table_frame = self.root_frame;
        let mut permissions = PagePermissions {
            writable: true,
            executable: true,
            user_accessible: true,
        };

        for (level, index) in indexes.iter().enumerate() {
            let entry = read_entry(self.hhdm_offset, table_frame, *index)?;
            if entry & ENTRY_PRESENT == 0 {
                return Ok(None);
            }
            permissions.writable &= entry & ENTRY_WRITABLE != 0;
            permissions.executable &= entry & ENTRY_NO_EXECUTE == 0;
            permissions.user_accessible &= entry & ENTRY_USER != 0;
            if level == 3 {
                return Ok(Some(permissions));
            }
            if entry & ENTRY_HUGE != 0 {
                return Err(Error::Paging(paging::Error::HugePageConflict));
            }
            table_frame = entry & ADDRESS_MASK;
        }
        Ok(None)
    }

    pub fn copy_from_user(&self, source: u64, output: &mut [u8]) -> Result<(), Error> {
        validate_user_range(source, output.len())?;
        if output.is_empty() {
            return Ok(());
        }

        let last_address = source + output.len() as u64 - 1;
        let last_page = last_address & !(PAGE_SIZE - 1);
        let mut page = source & !(PAGE_SIZE - 1);
        loop {
            let permissions = self
                .permissions_at(page)?
                .ok_or(Error::InvalidPagePermissions)?;
            if !permissions.user_accessible {
                return Err(Error::InvalidPagePermissions);
            }
            if page == last_page {
                break;
            }
            page = page
                .checked_add(PAGE_SIZE)
                .ok_or(Error::AddressNotCanonical)?;
        }

        let mut copied = 0;
        while copied < output.len() {
            let virtual_address = source + copied as u64;
            let physical_address = self
                .translate(virtual_address)?
                .ok_or(Error::InvalidPagePermissions)?;
            let physical_alias =
                physical_to_virtual(self.hhdm_offset, physical_address)? as *const u8;
            let page_offset = (physical_address & (PAGE_SIZE - 1)) as usize;
            let length = ((PAGE_SIZE as usize) - page_offset).min(output.len() - copied);
            unsafe {
                core::ptr::copy_nonoverlapping(
                    physical_alias,
                    output.as_mut_ptr().add(copied),
                    length,
                );
            }
            copied += length;
        }
        Ok(())
    }

    pub fn copy_to_user(&self, destination: u64, input: &[u8]) -> Result<(), Error> {
        validate_user_range(destination, input.len())?;
        if input.is_empty() {
            return Ok(());
        }

        let last_address = destination + input.len() as u64 - 1;
        let last_page = last_address & !(PAGE_SIZE - 1);
        let mut page = destination & !(PAGE_SIZE - 1);
        loop {
            let permissions = self
                .permissions_at(page)?
                .ok_or(Error::InvalidPagePermissions)?;
            if !permissions.user_accessible || !permissions.writable {
                return Err(Error::InvalidPagePermissions);
            }
            if page == last_page {
                break;
            }
            page = page
                .checked_add(PAGE_SIZE)
                .ok_or(Error::AddressNotCanonical)?;
        }

        let mut copied = 0;
        while copied < input.len() {
            let virtual_address = destination + copied as u64;
            let physical_address = self
                .translate(virtual_address)?
                .ok_or(Error::InvalidPagePermissions)?;
            let physical_alias =
                physical_to_virtual(self.hhdm_offset, physical_address)? as *mut u8;
            let page_offset = (physical_address & (PAGE_SIZE - 1)) as usize;
            let length = ((PAGE_SIZE as usize) - page_offset).min(input.len() - copied);
            unsafe {
                core::ptr::copy_nonoverlapping(input.as_ptr().add(copied), physical_alias, length);
            }
            copied += length;
        }
        Ok(())
    }
}
