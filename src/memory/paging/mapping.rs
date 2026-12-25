use crate::memory::MemoryMapError;

use super::{
    ADDRESS_MASK, ENTRY_HUGE, ENTRY_PRESENT, ENTRY_WRITABLE, Error, PageFlags, PageTableManager,
    flush_translation, page_flags, page_indexes, validate_physical_address,
};

impl<'a, 'entries, 'recycled> PageTableManager<'a, 'entries, 'recycled> {
    pub fn map_page(
        &mut self,
        virtual_address: u64,
        physical_address: u64,
        flags: PageFlags,
    ) -> Result<(), Error> {
        let indexes = page_indexes(virtual_address)?;
        validate_physical_address(physical_address)?;
        let leaf_flags = page_flags(flags, self.nx_enabled)?;

        let mut table_frame = self.root_frame;
        let mut table_frames = [self.root_frame, 0, 0, 0];
        let mut missing_level = None;
        for (level, index) in indexes[..3].iter().enumerate() {
            let entry = self.read_entry(table_frame, *index)?;
            if entry & ENTRY_PRESENT != 0 {
                if entry & ENTRY_HUGE != 0 {
                    return Err(Error::HugePageConflict);
                }
                table_frame = entry & ADDRESS_MASK;
                table_frames[level + 1] = table_frame;
                continue;
            }
            missing_level = Some(level);
            break;
        }

        if let Some(first_missing_level) = missing_level {
            let required_tables = 3 - first_missing_level;
            if self.owned_table_count + required_tables > self.owned_tables.len() {
                return Err(Error::OwnedTableCapacityExceeded);
            }

            let mut new_tables = [0; 3];
            for index in 0..required_tables {
                match self.allocate_zeroed_frame() {
                    Ok(frame) => new_tables[index] = frame,
                    Err(error) => {
                        for frame in new_tables[..index].iter().rev() {
                            self.allocator
                                .release_frame(*frame)
                                .map_err(Error::MemoryMap)?;
                        }
                        return Err(error);
                    }
                }
            }

            for level in first_missing_level..3 {
                let new_table = new_tables[level - first_missing_level];
                self.owned_tables[self.owned_table_count] = new_table;
                self.owned_table_count += 1;
                self.write_entry(
                    table_frame,
                    indexes[level],
                    new_table | ENTRY_PRESENT | ENTRY_WRITABLE,
                )?;
                table_frame = new_table;
                table_frames[level + 1] = table_frame;
            }
        } else {
            table_frame = table_frames[3];
        }

        let leaf_index = indexes[3];
        if self.read_entry(table_frame, leaf_index)? & ENTRY_PRESENT != 0 {
            return Err(Error::AlreadyMapped);
        }

        self.write_entry(table_frame, leaf_index, physical_address | leaf_flags)?;
        flush_translation(virtual_address);
        Ok(())
    }

    pub fn unmap_page(&mut self, virtual_address: u64) -> Result<Option<u64>, Error> {
        let indexes = page_indexes(virtual_address)?;
        let mut table_frame = self.root_frame;
        let mut table_frames = [0; 4];
        table_frames[0] = self.root_frame;

        for (level, index) in indexes[..3].iter().enumerate() {
            let entry = self.read_entry(table_frame, *index)?;
            if entry & ENTRY_PRESENT == 0 {
                return Ok(None);
            }
            if entry & ENTRY_HUGE != 0 {
                return Err(Error::HugePageConflict);
            }
            table_frame = entry & ADDRESS_MASK;
            table_frames[level + 1] = table_frame;
        }

        let leaf_index = indexes[3];
        let entry = self.read_entry(table_frame, leaf_index)?;
        if entry & ENTRY_PRESENT == 0 {
            return Ok(None);
        }

        let mut reclaim_frames = [0; 3];
        let mut parent_frames = [0; 3];
        let mut parent_indexes = [0; 3];
        let mut parent_entries = [0; 3];
        let mut reclaim_count = 0;
        for level in (1..=3).rev() {
            let child_table = table_frames[level];
            if !self.owns_table(child_table)
                || !self.table_is_empty_except(child_table, indexes[level])?
            {
                break;
            }
            let parent_frame = table_frames[level - 1];
            let parent_index = indexes[level - 1];
            let parent_entry = self.read_entry(parent_frame, parent_index)?;
            if parent_entry & ENTRY_PRESENT == 0 || parent_entry & ADDRESS_MASK != child_table {
                return Err(Error::PageTableCorrupted);
            }
            reclaim_frames[reclaim_count] = child_table;
            parent_frames[reclaim_count] = parent_frame;
            parent_indexes[reclaim_count] = parent_index;
            parent_entries[reclaim_count] = parent_entry;
            reclaim_count += 1;
        }

        if reclaim_count > 0 {
            match self
                .allocator
                .validate_release_frames(&reclaim_frames[..reclaim_count])
            {
                Ok(()) => {}
                Err(MemoryMapError::RecycleListFull) => reclaim_count = 0,
                Err(error) => return Err(Error::MemoryMap(error)),
            }
        }

        self.write_entry(table_frame, leaf_index, 0)?;
        for index in 0..reclaim_count {
            self.write_entry(parent_frames[index], parent_indexes[index], 0)?;
        }
        flush_translation(virtual_address);

        if reclaim_count > 0 {
            if let Err(error) = self
                .allocator
                .release_frames(&reclaim_frames[..reclaim_count])
            {
                for index in (0..reclaim_count).rev() {
                    self.write_entry(
                        parent_frames[index],
                        parent_indexes[index],
                        parent_entries[index],
                    )?;
                }
                self.write_entry(table_frame, leaf_index, entry)?;
                flush_translation(virtual_address);
                return Err(Error::MemoryMap(error));
            }
            for frame in &reclaim_frames[..reclaim_count] {
                self.remove_owned_table(*frame);
            }
        }
        Ok(Some(entry & ADDRESS_MASK))
    }
}
