use super::*;

pub fn yield_now() {
    schedule(ScheduleReason::Yield);
}

pub fn sleep_ticks(ticks: u64) {
    if ticks == 0 {
        yield_now();
    } else {
        schedule(ScheduleReason::Sleep(ticks));
    }
}

pub fn on_timer_tick() {
    let cpu_index = crate::smp::current_cpu_index();
    let interrupts_enabled = disable_interrupts();
    lock_scheduler_unchecked(cpu_index);
    let scheduler = scheduler_for_cpu(cpu_index);
    if !scheduler.initialized {
        unlock_scheduler(cpu_index);
        restore_interrupts(interrupts_enabled);
        return;
    }
    scheduler.ticks = scheduler.ticks.saturating_add(1);
    metrics::record_cpu_tick(cpu_index, scheduler.ticks);
    if scheduler.current.is_none() {
        metrics::record_cpu_idle_tick(cpu_index);
    }
    for index in 0..scheduler.tasks.len() {
        let process_id = {
            let task = &mut scheduler.tasks[index];
            if task.state == TaskState::Blocked && scheduler.ticks >= task.wake_at {
                task.state = TaskState::Ready;
                Some(task.process_id)
            } else {
                None
            }
        };
        if let Some(process_id) = process_id {
            set_process_state(process_id, UserProcessState::Ready);
        }
    }
    unlock_scheduler(cpu_index);
    restore_interrupts(interrupts_enabled);
    schedule(ScheduleReason::Preempt);
}

#[derive(Clone, Copy)]
pub(super) enum ScheduleReason {
    Yield,
    Preempt,
    Sleep(u64),
    Exit(i64),
}

pub(super) fn schedule(reason: ScheduleReason) {
    let interrupts_enabled = disable_interrupts();
    let cpu_index = crate::smp::current_cpu_index();
    lock_scheduler_unchecked(cpu_index);
    let switch = {
        let scheduler = scheduler_for_cpu(cpu_index);
        if !scheduler.initialized {
            None
        } else {
            let current = scheduler.current;
            if let Some(index) = current {
                match reason {
                    ScheduleReason::Yield | ScheduleReason::Preempt => {
                        if scheduler.tasks[index].state == TaskState::Running {
                            scheduler.tasks[index].state = TaskState::Ready;
                        }
                    }
                    ScheduleReason::Sleep(ticks) => {
                        scheduler.tasks[index].state = TaskState::Blocked;
                        scheduler.tasks[index].wake_at = scheduler.ticks.saturating_add(ticks);
                    }
                    ScheduleReason::Exit(status) => {
                        scheduler.tasks[index].exit_status = status;
                        scheduler.tasks[index].state = TaskState::Exited;
                    }
                }
                let task = &scheduler.tasks[index];
                let process_id = task.process_id;
                let process_state = match task.state {
                    TaskState::Ready => Some(UserProcessState::Ready),
                    TaskState::Running => Some(UserProcessState::Running),
                    TaskState::Blocked => Some(UserProcessState::Sleeping),
                    TaskState::Exited => Some(UserProcessState::Exited(task.exit_status)),
                    TaskState::Empty | TaskState::Reaping => None,
                };
                if let Some(process_state) = process_state {
                    set_process_state(process_id, process_state);
                }
            }

            let current_slot = current.unwrap_or(IDLE_SLOT);
            let next_slot = next_ready_slot(scheduler, current_slot);
            if next_slot == IDLE_SLOT && current_slot == IDLE_SLOT {
                None
            } else {
                let (old_stack_pointer, old_fx_state) = match current {
                    Some(index) => (
                        &mut scheduler.tasks[index].saved_stack_pointer as *mut usize,
                        &mut scheduler.tasks[index].fx_state as *mut FxState,
                    ),
                    None => (
                        &mut scheduler.idle_stack_pointer as *mut usize,
                        &mut scheduler.idle_fx_state as *mut FxState,
                    ),
                };
                let (new_stack_pointer, new_fx_state) = if next_slot == IDLE_SLOT {
                    scheduler.current = None;
                    (
                        scheduler.idle_stack_pointer,
                        &scheduler.idle_fx_state as *const FxState,
                    )
                } else {
                    scheduler.tasks[next_slot].state = TaskState::Running;
                    let process_id = scheduler.tasks[next_slot].process_id;
                    set_process_state(process_id, UserProcessState::Running);
                    scheduler.current = Some(next_slot);
                    (
                        scheduler.tasks[next_slot].saved_stack_pointer,
                        &scheduler.tasks[next_slot].fx_state as *const FxState,
                    )
                };
                let kernel_entry_stack_top = if next_slot == IDLE_SLOT {
                    None
                } else {
                    Some(scheduler.tasks[next_slot].kernel_entry_stack_top)
                };
                let next_root_frame = if next_slot == IDLE_SLOT {
                    scheduler.kernel_root_frame
                } else {
                    scheduler.tasks[next_slot]
                        .address_space
                        .as_ref()
                        .map_or(scheduler.kernel_root_frame, AddressSpace::root_frame)
                };
                let old_address_space = current
                    .and_then(|index| scheduler.tasks[index].address_space.as_ref())
                    .map_or(ptr::null(), |space| space as *const AddressSpace);
                let next_address_space = if next_slot == IDLE_SLOT {
                    ptr::null()
                } else {
                    scheduler.tasks[next_slot]
                        .address_space
                        .as_ref()
                        .map_or(ptr::null(), |space| space as *const AddressSpace)
                };
                let old_root_frame = current
                    .and_then(|index| scheduler.tasks[index].address_space.as_ref())
                    .map_or(scheduler.kernel_root_frame, AddressSpace::root_frame);
                scheduler.cursor = next_slot;
                Some((
                    old_stack_pointer,
                    new_stack_pointer,
                    old_fx_state,
                    new_fx_state,
                    kernel_entry_stack_top,
                    old_address_space,
                    old_root_frame,
                    next_address_space,
                    next_root_frame,
                ))
            }
        }
    };

    if let Some((
        _,
        _,
        _,
        _,
        kernel_entry_stack_top,
        old_address_space,
        old_root_frame,
        next_address_space,
        next_root_frame,
    )) = switch
    {
        if read_cr3() & ADDRESS_MASK != old_root_frame {
            crate::arch::x86_64::halt();
        }
        if old_root_frame != next_root_frame {
            if !next_address_space.is_null()
                && unsafe { &*next_address_space }
                    .mark_active_on_cpu(cpu_index)
                    .is_err()
            {
                crate::arch::x86_64::halt();
            }
            write_cr3(next_root_frame);
            if !old_address_space.is_null()
                && unsafe { &*old_address_space }
                    .mark_inactive_on_cpu(cpu_index)
                    .is_err()
            {
                crate::arch::x86_64::halt();
            }
        }
        let stack_update = match kernel_entry_stack_top {
            Some(stack_top) => crate::arch::x86_64::set_kernel_entry_stack(cpu_index, stack_top),
            None => crate::arch::x86_64::reset_kernel_entry_stack(cpu_index),
        };
        if stack_update.is_err() {
            crate::arch::x86_64::halt();
        }
    }
    unlock_scheduler(cpu_index);
    if let Some((old_stack_pointer, new_stack_pointer, old_fx_state, new_fx_state, _, _, _, _, _)) =
        switch
    {
        unsafe {
            task_context_switch(
                old_stack_pointer,
                new_stack_pointer,
                old_fx_state,
                new_fx_state,
            );
        }
    }
    restore_interrupts(interrupts_enabled);
}
