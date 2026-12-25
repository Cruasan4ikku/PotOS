use crate::address_space::{AddressSpace, UserPageFlags};
use crate::memory::{FrameAllocator, PAGE_SIZE};

use super::parse::read_u64;
use super::*;

impl<'file> ElfImage<'file> {
    pub fn entry(&self) -> u64 {
        self.entry
    }

    pub fn segment_count(&self) -> usize {
        self.segment_count
    }

    pub fn image_page_count(&self) -> u64 {
        self.image_page_count
    }

    pub fn is_position_independent(&self) -> bool {
        self.position_independent
    }

    pub fn needed_library_name(&self) -> Result<Option<&[u8]>, Error> {
        let Some(dynamic) = self.dynamic else {
            return Ok(None);
        };
        dynamic
            .needed_name_offset
            .map(|offset| self.dynamic_string(&dynamic, offset))
            .transpose()
    }

    pub fn soname(&self) -> Result<Option<&[u8]>, Error> {
        let Some(dynamic) = self.dynamic else {
            return Ok(None);
        };
        dynamic
            .soname_offset
            .map(|offset| self.dynamic_string(&dynamic, offset))
            .transpose()
    }

    pub fn load_into(
        &self,
        address_space: &mut AddressSpace,
        allocator: &mut FrameAllocator<'_, '_>,
    ) -> Result<(), Error> {
        self.load_segments_into(address_space, allocator)?;
        self.apply_relocations(address_space, None)
    }

    pub fn load_segments_into(
        &self,
        address_space: &mut AddressSpace,
        allocator: &mut FrameAllocator<'_, '_>,
    ) -> Result<(), Error> {
        for segment in &self.segments[..self.segment_count] {
            let page_flags = if segment.flags & PF_X != 0 {
                UserPageFlags::Executable
            } else if segment.flags & PF_W != 0 {
                UserPageFlags::Writable
            } else {
                UserPageFlags::ReadOnly
            };
            let file_end_virtual = segment.virtual_address + segment.file_size as u64;
            let mut page = segment.page_start;
            while page < segment.page_end {
                let alias = address_space
                    .allocate_user_page(allocator, page, page_flags)
                    .map_err(Error::AddressSpace)?;
                let original_page = page - self.load_bias;
                let copy_start = original_page.max(segment.virtual_address);
                let copy_end = (original_page + PAGE_SIZE).min(file_end_virtual);
                if copy_start < copy_end {
                    let source_offset =
                        segment.file_offset + (copy_start - segment.virtual_address) as usize;
                    let destination_offset = (copy_start - original_page) as usize;
                    let length = (copy_end - copy_start) as usize;
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            self.bytes.as_ptr().add(source_offset),
                            alias.add(destination_offset),
                            length,
                        );
                    }
                }
                page += PAGE_SIZE;
            }
        }
        Ok(())
    }

    pub fn apply_relocations(
        &self,
        address_space: &mut AddressSpace,
        shared_object: Option<&Self>,
    ) -> Result<(), Error> {
        for index in 0..self.rela_count {
            let offset = self.rela_file_offset + index * RELA_ENTRY_SIZE;
            let target = read_u64(self.bytes, offset)?
                .checked_add(self.load_bias)
                .ok_or(Error::InvalidRelocation)?;
            let info = read_u64(self.bytes, offset + 8)?;
            let addend = read_u64(self.bytes, offset + 16)? as i64;
            let symbol_index = usize::try_from(info >> 32).map_err(|_| Error::InvalidRelocation)?;
            let value = match info as u32 {
                R_X86_64_RELATIVE if symbol_index == 0 => i64::try_from(self.load_bias)
                    .ok()
                    .and_then(|bias| bias.checked_add(addend))
                    .filter(|value| *value >= 0 && (*value as u64) < USER_ADDRESS_LIMIT)
                    .ok_or(Error::InvalidRelocation)?
                    as u64,
                R_X86_64_GLOB_DAT if !self.shared_object && addend == 0 => {
                    let library = shared_object.ok_or(Error::UnresolvedSymbol)?;
                    let name = self.symbol_name(symbol_index)?;
                    let expected_type = self.symbol_type(symbol_index)?;
                    library.resolve_symbol(name, expected_type)?
                }
                _ => return Err(Error::UnsupportedRelocation),
            };
            address_space
                .copy_to_user(target, &value.to_le_bytes())
                .map_err(|_| Error::InvalidRelocation)?;
        }
        Ok(())
    }
}
