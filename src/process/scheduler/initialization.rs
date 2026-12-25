use super::*;

pub fn allocate_guarded_bootstrap_stack(cpu_index: usize) -> Result<usize, Error> {
    if cpu_index >= CPU_COUNT {
        return Err(Error::InvalidCpu);
    }

    crate::memory::with_global_allocator(|allocator| {
        let mut manager =
            os_kernel::paging::PageTableManager::new(allocator, crate::current_hhdm_offset())
                .map_err(|_| Error::StackAllocationFailed)?;
        let stack_offset_pages = (cpu_index as u64)
            .checked_mul(BOOTSTRAP_STACK_SLOT_PAGES)
            .and_then(|offset| {
                BOOTSTRAP_STACK_SLOT_BASE
                    .checked_mul(KERNEL_STACK_SLOT_PAGES)
                    .and_then(|base| base.checked_add(offset))
            })
            .ok_or(Error::StackAllocationFailed)?;
        let guard_page = KERNEL_STACK_ARENA_BASE
            .checked_add(
                stack_offset_pages
                    .checked_mul(os_kernel::memory::PAGE_SIZE)
                    .ok_or(Error::StackAllocationFailed)?,
            )
            .ok_or(Error::StackAllocationFailed)?;
        os_kernel::paging::map_kernel_bootstrap_stack(&mut manager, guard_page)
            .map(|stack_top| stack_top as usize)
            .map_err(|error| {
                if error == os_kernel::paging::Error::StackRollbackFailed {
                    Error::StackRollbackFailed
                } else {
                    Error::StackAllocationFailed
                }
            })
    })
    .map_err(|_| Error::StackAllocationFailed)?
}

pub fn initialize_cpu(cpu_index: usize) -> Result<(), Error> {
    if cpu_index >= CPU_COUNT {
        return Err(Error::InvalidCpu);
    }

    let interrupts_enabled = disable_interrupts();
    let scheduler = scheduler_for_cpu(cpu_index);
    if scheduler.initialized {
        restore_interrupts(interrupts_enabled);
        return Err(Error::AlreadyInitialized);
    }

    let stack_tops = crate::memory::with_global_allocator(|allocator| {
        let mut manager =
            os_kernel::paging::PageTableManager::new(allocator, crate::current_hhdm_offset())
                .map_err(|_| Error::StackAllocationFailed)?;

        let mut guard_pages = [0u64; STACKS_PER_CPU];
        let mut guard_count = 0;
        for task_index in 0..SCHEDULER_TASK_COUNT {
            for stack_index in 0..2 {
                let slot =
                    (cpu_index * SCHEDULER_TASK_COUNT * 2 + task_index * 2 + stack_index) as u64;
                let guard_page = KERNEL_STACK_ARENA_BASE
                    .checked_add(slot * KERNEL_STACK_SLOT_PAGES * os_kernel::memory::PAGE_SIZE)
                    .ok_or(Error::StackAllocationFailed)?;
                guard_pages[guard_count] = guard_page;
                guard_count += 1;
            }
        }
        let tss_guard_base = KERNEL_STACK_ARENA_BASE
            .checked_add(
                TSS_STACK_SLOT_BASE
                    .checked_add((cpu_index * 2) as u64)
                    .and_then(|slot| slot.checked_mul(KERNEL_STACK_SLOT_PAGES))
                    .and_then(|pages| pages.checked_mul(os_kernel::memory::PAGE_SIZE))
                    .ok_or(Error::StackAllocationFailed)?,
            )
            .ok_or(Error::StackAllocationFailed)?;
        guard_pages[guard_count] = tss_guard_base;
        guard_count += 1;
        let double_fault_guard = tss_guard_base
            .checked_add(KERNEL_STACK_SLOT_PAGES * os_kernel::memory::PAGE_SIZE)
            .ok_or(Error::StackAllocationFailed)?;
        guard_pages[guard_count] = double_fault_guard;
        guard_count += 1;

        let mut mapped_stack_tops = [0usize; STACKS_PER_CPU];
        let mut mapped_count = 0;
        while mapped_count < guard_count {
            match os_kernel::paging::map_kernel_stack(&mut manager, guard_pages[mapped_count]) {
                Ok(stack_top) => {
                    mapped_stack_tops[mapped_count] = stack_top as usize;
                    mapped_count += 1;
                }
                Err(error) => {
                    if rollback_kernel_stacks(&mut manager, &guard_pages, mapped_count).is_err()
                        || error == os_kernel::paging::Error::StackRollbackFailed
                    {
                        return Err(Error::StackRollbackFailed);
                    }
                    return Err(Error::StackAllocationFailed);
                }
            }
        }

        let mut stack_tops = [[0usize; 2]; SCHEDULER_TASK_COUNT];
        for (task_index, task_stack_tops) in stack_tops.iter_mut().enumerate() {
            for (stack_index, stack_top) in task_stack_tops.iter_mut().enumerate() {
                *stack_top = mapped_stack_tops[task_index * 2 + stack_index];
            }
        }
        let privilege_stack_top = mapped_stack_tops[STACKS_PER_CPU - 2];
        let double_fault_stack_top = mapped_stack_tops[STACKS_PER_CPU - 1];
        if crate::arch::x86_64::use_guarded_tss_stacks(
            cpu_index,
            privilege_stack_top,
            double_fault_stack_top,
        )
        .is_err()
        {
            if rollback_kernel_stacks(&mut manager, &guard_pages, mapped_count).is_err() {
                return Err(Error::StackRollbackFailed);
            }
            return Err(Error::StackAllocationFailed);
        }
        Ok(stack_tops)
    })
    .map_err(|_| Error::StackAllocationFailed)??;

    for (task, [stack_top, kernel_entry_stack_top]) in scheduler.tasks.iter_mut().zip(stack_tops) {
        task.stack_top = stack_top;
        task.kernel_entry_stack_top = kernel_entry_stack_top;
    }
    scheduler.tasks[0].initialize(workers::worker_one);
    scheduler.tasks[1].initialize(workers::worker_two);
    scheduler.kernel_root_frame = read_cr3() & ADDRESS_MASK;
    initialize_fx_states(scheduler);
    scheduler.initialized = true;
    restore_interrupts(interrupts_enabled);
    Ok(())
}

fn rollback_kernel_stacks(
    manager: &mut os_kernel::paging::PageTableManager<'_, '_, '_>,
    guard_pages: &[u64; STACKS_PER_CPU],
    mapped_count: usize,
) -> Result<(), Error> {
    for guard_page in guard_pages[..mapped_count].iter().rev() {
        let stack_start = guard_page
            .checked_add(os_kernel::memory::PAGE_SIZE)
            .ok_or(Error::StackRollbackFailed)?;
        for page_index in (0..KERNEL_STACK_PAGE_COUNT).rev() {
            let address = stack_start
                .checked_add(page_index as u64 * os_kernel::memory::PAGE_SIZE)
                .ok_or(Error::StackRollbackFailed)?;
            let frame = manager
                .unmap_page(address)
                .map_err(|_| Error::StackRollbackFailed)?
                .ok_or(Error::StackRollbackFailed)?;
            manager
                .release_frame(frame)
                .map_err(|_| Error::StackRollbackFailed)?;
        }
    }
    Ok(())
}
