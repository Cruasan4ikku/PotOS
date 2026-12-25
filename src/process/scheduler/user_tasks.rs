use os_kernel::address_space::AddressSpace;

use core::sync::atomic::Ordering;

use super::{
    CPU_COUNT, Error, NEXT_USER_CPU, ScheduleReason, TaskState, USER_HEAP_BASE,
    USER_HEAP_MAX_PAGES, USER_TASK_COUNT, USER_TASK_START, allocate_process, lock_scheduler,
    schedule, user_task_bootstrap,
};

pub fn is_current_user_task() -> bool {
    let cpu_index = crate::smp::current_cpu_index();
    let Ok(scheduler) = lock_scheduler(cpu_index) else {
        return false;
    };
    scheduler.current.is_some_and(|index| {
        scheduler.tasks[index].address_space.is_some()
            && scheduler.tasks[index].state == TaskState::Running
    })
}

pub fn current_user_process_id() -> Option<u64> {
    let cpu_index = crate::smp::current_cpu_index();
    let scheduler = lock_scheduler(cpu_index).ok()?;
    scheduler.current.and_then(|index| {
        let task = &scheduler.tasks[index];
        (task.address_space.is_some() && task.state == TaskState::Running)
            .then_some(task.process_id)
    })
}

pub fn grow_current_user_heap_page() -> Result<u64, Error> {
    let cpu_index = crate::smp::current_cpu_index();
    match crate::memory::with_global_allocator(|allocator| {
        let mut scheduler = lock_scheduler(cpu_index)?;
        let index = scheduler.current.ok_or(Error::UserHeapUnavailable)?;
        let task = &mut scheduler.tasks[index];
        if task.state != TaskState::Running || task.address_space.is_none() {
            return Err(Error::UserHeapUnavailable);
        }
        if task.user_heap_pages >= USER_HEAP_MAX_PAGES {
            return Err(Error::UserHeapLimitReached);
        }
        let offset = (task.user_heap_pages as u64)
            .checked_mul(crate::memory::PAGE_SIZE)
            .ok_or(Error::UserHeapLimitReached)?;
        let address = USER_HEAP_BASE
            .checked_add(offset)
            .ok_or(Error::UserHeapLimitReached)?;
        task.address_space
            .as_mut()
            .ok_or(Error::UserHeapUnavailable)?
            .allocate_user_page(
                allocator,
                address,
                os_kernel::address_space::UserPageFlags::Writable,
            )
            .map_err(|_| Error::UserHeapAllocationFailed)?;
        task.user_heap_pages += 1;
        Ok(address)
    }) {
        Ok(result) => result,
        Err(_) => Err(Error::UserHeapAllocationFailed),
    }
}

pub fn copy_from_current_user(source: u64, output: &mut [u8]) -> Result<(), ()> {
    let cpu_index = crate::smp::current_cpu_index();
    let scheduler = lock_scheduler(cpu_index).map_err(|_| ())?;
    let address_space = scheduler
        .current
        .and_then(|index| scheduler.tasks[index].address_space.as_ref())
        .ok_or(())?;
    address_space.copy_from_user(source, output).map_err(|_| ())
}

pub fn copy_to_current_user(destination: u64, input: &[u8]) -> Result<(), ()> {
    let cpu_index = crate::smp::current_cpu_index();
    let scheduler = lock_scheduler(cpu_index).map_err(|_| ())?;
    let address_space = scheduler
        .current
        .and_then(|index| scheduler.tasks[index].address_space.as_ref())
        .ok_or(())?;
    address_space
        .copy_to_user(destination, input)
        .map_err(|_| ())
}

pub fn yield_current_user_task() {
    schedule(ScheduleReason::Yield);
}

pub fn sleep_current_user_task(ticks: u64) {
    if !is_current_user_task() {
        crate::arch::x86_64::halt();
    }
    if ticks == 0 {
        schedule(ScheduleReason::Yield);
    } else {
        schedule(ScheduleReason::Sleep(ticks));
    }
}

pub fn exit_current_user_task(status: i64) -> ! {
    let Some(process_id) = current_user_process_id() else {
        crate::arch::x86_64::halt();
    };
    crate::fs_service::close_process(process_id);
    crate::input_service::close_process(process_id);
    crate::graphics_service::close_process(process_id);
    crate::audio_service::close_process(process_id);
    crate::tls_service::close_process(process_id);
    if crate::socket_service::close_process(process_id).is_err() {
        crate::serial::write_str("Network: failed to release process UDP sockets\r\n");
        crate::arch::x86_64::halt();
    }
    schedule(ScheduleReason::Exit(status));
    crate::arch::x86_64::halt()
}

pub fn take_exited_user_space(cpu_index: usize) -> Option<(u64, AddressSpace, i64)> {
    if cpu_index >= CPU_COUNT || cpu_index != crate::smp::current_cpu_index() {
        return None;
    }

    let mut scheduler = lock_scheduler(cpu_index).ok()?;
    let exited = scheduler.tasks[USER_TASK_START..]
        .iter_mut()
        .find_map(|task| {
            if task.state != TaskState::Exited {
                return None;
            }
            task.state = TaskState::Reaping;
            task.address_space.take().map(|address_space| {
                let process_id = task.process_id;
                let status = task.exit_status;
                (process_id, address_space, status)
            })
        });
    exited
}

pub fn restore_exited_user_space(
    cpu_index: usize,
    process_id: u64,
    address_space: AddressSpace,
) -> Result<bool, AddressSpace> {
    if cpu_index >= CPU_COUNT || cpu_index != crate::smp::current_cpu_index() {
        return Err(address_space);
    }

    let Ok(mut scheduler) = lock_scheduler(cpu_index) else {
        return Err(address_space);
    };
    let task = scheduler.tasks[USER_TASK_START..].iter_mut().find(|task| {
        task.state == TaskState::Reaping
            && task.process_id == process_id
            && task.address_space.is_none()
    });
    let result = if let Some(task) = task {
        task.address_space = Some(address_space);
        task.state = TaskState::Exited;
        let notify = !task.reclaim_deferred;
        task.reclaim_deferred = true;
        Ok(notify)
    } else {
        Err(address_space)
    };
    result
}

pub fn finish_exited_user_space(cpu_index: usize, process_id: u64) -> bool {
    if cpu_index >= CPU_COUNT || cpu_index != crate::smp::current_cpu_index() {
        return false;
    }

    let Ok(mut scheduler) = lock_scheduler(cpu_index) else {
        return false;
    };
    let task = scheduler.tasks[USER_TASK_START..].iter_mut().find(|task| {
        task.state == TaskState::Reaping
            && task.process_id == process_id
            && task.address_space.is_none()
    });
    if let Some(task) = task {
        task.state = TaskState::Empty;
        task.entry = None;
        task.process_id = 0;
        task.user_entry = 0;
        task.user_stack = 0;
        task.user_argc = 0;
        task.user_argv = 0;
        task.user_heap_pages = 0;
        task.exit_status = 0;
        task.reclaim_deferred = false;
        task.wake_at = 0;
        true
    } else {
        false
    }
}

pub fn can_defer_address_space_reclaim(cpu_index: usize) -> bool {
    if cpu_index >= CPU_COUNT || cpu_index != crate::smp::current_cpu_index() {
        return false;
    }

    let Ok(scheduler) = lock_scheduler(cpu_index) else {
        return false;
    };
    let can_defer =
        scheduler.initialized && scheduler.deferred_reclaims.iter().any(Option::is_none);
    can_defer
}

pub fn defer_address_space_reclaim(
    cpu_index: usize,
    address_space: AddressSpace,
) -> Result<(), AddressSpace> {
    if cpu_index >= CPU_COUNT || cpu_index != crate::smp::current_cpu_index() {
        return Err(address_space);
    }

    let Ok(mut scheduler) = lock_scheduler(cpu_index) else {
        return Err(address_space);
    };
    let result = if scheduler.initialized {
        if let Some(slot) = scheduler
            .deferred_reclaims
            .iter_mut()
            .find(|slot| slot.is_none())
        {
            *slot = Some(address_space);
            Ok(())
        } else {
            Err(address_space)
        }
    } else {
        Err(address_space)
    };
    result
}

pub fn take_deferred_address_space_reclaim(cpu_index: usize) -> Option<(usize, AddressSpace)> {
    if cpu_index >= CPU_COUNT || cpu_index != crate::smp::current_cpu_index() {
        return None;
    }

    let mut scheduler = lock_scheduler(cpu_index).ok()?;
    let deferred = scheduler
        .deferred_reclaims
        .iter_mut()
        .enumerate()
        .find_map(|(index, slot)| slot.take().map(|address_space| (index, address_space)));
    deferred
}

pub fn restore_deferred_address_space_reclaim(
    cpu_index: usize,
    slot_index: usize,
    address_space: AddressSpace,
) -> Result<(), AddressSpace> {
    if cpu_index >= CPU_COUNT
        || cpu_index != crate::smp::current_cpu_index()
        || slot_index >= USER_TASK_COUNT
    {
        return Err(address_space);
    }

    let Ok(mut scheduler) = lock_scheduler(cpu_index) else {
        return Err(address_space);
    };
    let slot = &mut scheduler.deferred_reclaims[slot_index];
    let result = if slot.is_none() {
        *slot = Some(address_space);
        Ok(())
    } else {
        Err(address_space)
    };
    result
}

pub fn install_user_task(
    cpu_index: usize,
    address_space: AddressSpace,
    entry: usize,
    stack: usize,
    argc: usize,
    argv: usize,
) -> Result<u64, (Error, AddressSpace)> {
    if cpu_index >= CPU_COUNT {
        return Err((Error::InvalidCpu, address_space));
    }
    if entry == 0 || stack == 0 || stack & 0xF != 8 || argc > 16 || argv == 0 {
        return Err((Error::InvalidUserImage, address_space));
    }

    let entry_permissions = match address_space.permissions_at(entry as u64) {
        Ok(permissions) => permissions,
        Err(_) => return Err((Error::InvalidUserImage, address_space)),
    };
    let stack_permissions = match address_space.permissions_at(stack.saturating_sub(1) as u64) {
        Ok(permissions) => permissions,
        Err(_) => return Err((Error::InvalidUserImage, address_space)),
    };
    let argument_permissions = match address_space.permissions_at(argv as u64) {
        Ok(permissions) => permissions,
        Err(_) => return Err((Error::InvalidUserImage, address_space)),
    };
    if !entry_permissions.is_some_and(|permissions| {
        permissions.user_accessible && permissions.executable && !permissions.writable
    }) || !stack_permissions.is_some_and(|permissions| {
        permissions.user_accessible && permissions.writable && !permissions.executable
    }) || !argument_permissions.is_some_and(|permissions| {
        permissions.user_accessible && permissions.writable && !permissions.executable
    }) {
        return Err((Error::InvalidUserImage, address_space));
    }

    let mut scheduler = match lock_scheduler(cpu_index) {
        Ok(scheduler) => scheduler,
        Err(error) => return Err((error, address_space)),
    };
    if !scheduler.initialized {
        return Err((Error::SchedulerNotInitialized, address_space));
    }
    let task_slot = scheduler.tasks[USER_TASK_START..]
        .iter()
        .position(|task| task.state == TaskState::Empty)
        .map(|index| index + USER_TASK_START);
    let Some(task_slot) = task_slot else {
        return Err((Error::UserTaskTableFull, address_space));
    };
    let process_id = match allocate_process(cpu_index) {
        Ok(process_id) => process_id,
        Err(error) => return Err((error, address_space)),
    };

    let default_fx_state = scheduler.default_fx_state.0;
    scheduler.tasks[task_slot]
        .fx_state
        .0
        .copy_from_slice(&default_fx_state);
    let task = &mut scheduler.tasks[task_slot];
    task.initialize(user_task_bootstrap);
    task.address_space = Some(address_space);
    task.process_id = process_id;
    task.user_entry = entry;
    task.user_stack = stack;
    task.user_argc = argc;
    task.user_argv = argv;
    task.user_heap_pages = 0;
    task.reclaim_deferred = false;
    Ok(process_id)
}

pub fn active_user_task_count(cpu_index: usize) -> usize {
    let Ok(scheduler) = lock_scheduler(cpu_index) else {
        return 0;
    };
    let count = scheduler.tasks[USER_TASK_START..]
        .iter()
        .filter(|task| task.state != TaskState::Empty)
        .count();
    count
}

pub fn choose_user_task_cpu() -> usize {
    let cpu_count = crate::smp::scheduler_cpu_count().min(CPU_COUNT);
    let active_mask = crate::smp::active_scheduler_mask();
    if cpu_count <= 1 || active_mask == 0 {
        return 0;
    }

    let start = NEXT_USER_CPU.fetch_add(1, Ordering::Relaxed) % cpu_count;
    let mut selected_cpu = 0;
    let mut selected_count = usize::MAX;
    for offset in 0..cpu_count {
        let cpu_index = (start + offset) % cpu_count;
        if active_mask & (1u64 << cpu_index) == 0 {
            continue;
        }
        let count = active_user_task_count(cpu_index);
        if count < selected_count {
            selected_cpu = cpu_index;
            selected_count = count;
        }
    }
    selected_cpu
}
