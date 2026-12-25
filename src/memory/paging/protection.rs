use super::tlb::flush_all_translations;
use super::{
    ADDRESS_MASK, ENTRY_HUGE, ENTRY_NO_EXECUTE, ENTRY_PRESENT, ENTRY_USER, ENTRY_WRITABLE, Error,
    INDEX_MASK, MappingAudit, PAGE_SIZE, PagePermissions, PageTableManager, canonicalize,
    is_canonical,
};

impl<'a, 'entries, 'recycled> PageTableManager<'a, 'entries, 'recycled> {
    pub fn protect_hhdm_no_execute(
        &mut self,
        physical_address_limit: u64,
        kernel_start: u64,
        kernel_end: u64,
    ) -> Result<(), Error> {
        if physical_address_limit == 0
            || self.hhdm_offset & (PAGE_SIZE - 1) != 0
            || kernel_start >= kernel_end
        {
            return Err(Error::InvalidHhdm);
        }
        let hhdm_end = self
            .hhdm_offset
            .checked_add(physical_address_limit - 1)
            .ok_or(Error::InvalidHhdm)?;
        let hhdm_end_exclusive = hhdm_end.checked_add(1).ok_or(Error::InvalidHhdm)?;
        let kernel_last = kernel_end.checked_sub(1).ok_or(Error::InvalidHhdm)?;
        if !is_canonical(self.hhdm_offset)
            || !is_canonical(hhdm_end)
            || !is_canonical(kernel_start)
            || !is_canonical(kernel_last)
        {
            return Err(Error::InvalidHhdm);
        }
        if self.hhdm_offset < kernel_end && kernel_start < hhdm_end_exclusive {
            return Err(Error::HhdmOverlapsKernel);
        }

        let changed = self.protect_range_no_execute(
            self.root_frame,
            0,
            self.hhdm_offset,
            hhdm_end_exclusive,
        )?;
        if changed {
            flush_all_translations();
        }
        Ok(())
    }

    pub fn audit_mappings(
        &self,
        kernel_start: u64,
        kernel_end: u64,
        hhdm_start: u64,
        physical_address_limit: u64,
    ) -> Result<MappingAudit, Error> {
        if kernel_start >= kernel_end || physical_address_limit == 0 {
            return Err(Error::InvalidHhdm);
        }
        let hhdm_end = hhdm_start
            .checked_add(physical_address_limit)
            .ok_or(Error::InvalidHhdm)?;
        if !is_canonical(kernel_start)
            || !is_canonical(kernel_end - 1)
            || !is_canonical(hhdm_start)
            || !is_canonical(hhdm_end - 1)
        {
            return Err(Error::InvalidHhdm);
        }

        let mut audit = MappingAudit::default();
        self.audit_table(
            self.root_frame,
            0,
            0,
            PagePermissions {
                writable: true,
                executable: true,
                user_accessible: true,
            },
            kernel_start,
            kernel_end,
            hhdm_start,
            hhdm_end,
            &mut audit,
        )?;
        Ok(audit)
    }

    #[allow(clippy::too_many_arguments)]
    fn audit_table(
        &self,
        table_frame: u64,
        level: usize,
        prefix: u64,
        inherited_permissions: PagePermissions,
        kernel_start: u64,
        kernel_end: u64,
        hhdm_start: u64,
        hhdm_end: u64,
        audit: &mut MappingAudit,
    ) -> Result<(), Error> {
        let shift = [39, 30, 21, 12][level];
        for index in 0..512 {
            let entry = self.read_entry(table_frame, index)?;
            if entry & ENTRY_PRESENT == 0 {
                continue;
            }

            let permissions = PagePermissions {
                writable: inherited_permissions.writable && entry & ENTRY_WRITABLE != 0,
                executable: inherited_permissions.executable && entry & ENTRY_NO_EXECUTE == 0,
                user_accessible: inherited_permissions.user_accessible && entry & ENTRY_USER != 0,
            };
            let virtual_base = prefix | ((index as u64) << shift);
            let is_huge = (level == 1 || level == 2) && entry & ENTRY_HUGE != 0;
            if level == 3 || is_huge {
                let address = canonicalize(virtual_base);
                let size = 1u64 << shift;
                let mapping_end = address.saturating_add(size);
                let in_kernel = address < kernel_end && kernel_start < mapping_end;
                let in_hhdm = address < hhdm_end && hhdm_start < mapping_end;

                audit.leaf_mappings = audit.leaf_mappings.saturating_add(1);
                if permissions.writable && permissions.executable {
                    audit.writable_executable_mappings =
                        audit.writable_executable_mappings.saturating_add(1);
                }
                if permissions.user_accessible {
                    audit.user_accessible_mappings =
                        audit.user_accessible_mappings.saturating_add(1);
                }
                if permissions.executable && !in_kernel {
                    audit.executable_non_kernel_mappings =
                        audit.executable_non_kernel_mappings.saturating_add(1);
                }
                if !in_kernel && !in_hhdm {
                    audit.unclassified_mappings = audit.unclassified_mappings.saturating_add(1);
                    if audit.first_unclassified_address.is_none() {
                        audit.first_unclassified_address = Some(address);
                        audit.first_unclassified_permissions = Some(permissions);
                    }
                }
            } else {
                self.audit_table(
                    entry & ADDRESS_MASK,
                    level + 1,
                    virtual_base,
                    permissions,
                    kernel_start,
                    kernel_end,
                    hhdm_start,
                    hhdm_end,
                    audit,
                )?;
            }
        }
        Ok(())
    }

    fn protect_range_no_execute(
        &mut self,
        table_frame: u64,
        level: usize,
        start: u64,
        end: u64,
    ) -> Result<bool, Error> {
        let shift = [39, 30, 21, 12][level];
        let entry_size = 1u64 << shift;
        let first_index = ((start >> shift) & INDEX_MASK) as usize;
        let last_index = (((end - 1) >> shift) & INDEX_MASK) as usize;
        let first_base = start & !(entry_size - 1);
        let mut changed = false;

        for index in first_index..=last_index {
            let entry = self.read_entry(table_frame, index)?;
            if entry & ENTRY_PRESENT == 0 {
                continue;
            }
            let index_offset = (index - first_index) as u64 * entry_size;
            let entry_base = first_base
                .checked_add(index_offset)
                .ok_or(Error::InvalidHhdm)?;
            let entry_end = entry_base.saturating_add(entry_size);
            let overlap_start = start.max(entry_base);
            let overlap_end = end.min(entry_end);
            let is_huge = (level == 1 || level == 2) && entry & ENTRY_HUGE != 0;

            if (overlap_start == entry_base && overlap_end == entry_end) || level == 3 || is_huge {
                if entry & ENTRY_NO_EXECUTE == 0 {
                    self.write_entry(table_frame, index, entry | ENTRY_NO_EXECUTE)?;
                    changed = true;
                }
            } else {
                changed |= self.protect_range_no_execute(
                    entry & ADDRESS_MASK,
                    level + 1,
                    overlap_start,
                    overlap_end,
                )?;
            }
        }
        Ok(changed)
    }
}
