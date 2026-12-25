use core::arch::asm;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use os_kernel::address_space::AddressSpace;

use io::{disable_interrupts, read_cr3, restore_interrupts, write_cr3};

const KERNEL_TASK_COUNT: usize = 2;
const USER_TASK_START: usize = KERNEL_TASK_COUNT;
const USER_TASK_COUNT: usize = 4;
const USER_PROCESS_TABLE_CAPACITY: usize = 16;
const SCHEDULER_TASK_COUNT: usize = KERNEL_TASK_COUNT + USER_TASK_COUNT;
const IDLE_SLOT: usize = SCHEDULER_TASK_COUNT;
const SLOT_COUNT: usize = SCHEDULER_TASK_COUNT + 1;
const KERNEL_STACK_ARENA_BASE: u64 = 0xFFFF_F700_0000_0000;
const KERNEL_STACK_SLOT_PAGES: u64 = 5;
const KERNEL_STACK_PAGE_COUNT: usize = (KERNEL_STACK_SLOT_PAGES - 1) as usize;
const STACKS_PER_CPU: usize = SCHEDULER_TASK_COUNT * 2 + 2;
const TSS_STACK_SLOT_BASE: u64 = (CPU_COUNT * SCHEDULER_TASK_COUNT * 2) as u64;
const BOOTSTRAP_STACK_SLOT_BASE: u64 = TSS_STACK_SLOT_BASE + (CPU_COUNT * 2) as u64;
const BOOTSTRAP_STACK_SLOT_PAGES: u64 = 17;
const ADDRESS_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const CPU_COUNT: usize = crate::smp::MAX_CPU_COUNT;
const MAX_HEAP_STRESS_ALLOCATIONS: usize = 1024;
const HEAP_STRESS_BYTES: usize = 1024 * 1024;
const USER_HEAP_BASE: u64 = 0x0000_0000_6000_0000;
const USER_HEAP_MAX_PAGES: usize = os_abi::USER_HEAP_MAX_PAGES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    AlreadyInitialized,
    InvalidCpu,
    SchedulerNotInitialized,
    UserTaskTableFull,
    ProcessTableFull,
    ProcessIdExhausted,
    InvalidUserImage,
    StackAllocationFailed,
    StackRollbackFailed,
    UserHeapUnavailable,
    UserHeapLimitReached,
    UserHeapAllocationFailed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TaskState {
    Empty,
    Ready,
    Running,
    Blocked,
    Exited,
    Reaping,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserProcessState {
    Ready,
    Running,
    Sleeping,
    Exited(i64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserProcessInfo {
    pub pid: u64,
    pub cpu_index: usize,
    pub state: UserProcessState,
}

#[path = "scheduler/initialization.rs"]
mod initialization;
#[path = "scheduler/io.rs"]
mod io;
#[path = "scheduler/runtime.rs"]
mod runtime;
pub use initialization::{allocate_guarded_bootstrap_stack, initialize_cpu};
use runtime::{ScheduleReason, schedule};
pub use runtime::{on_timer_tick, sleep_ticks, yield_now};
#[path = "scheduler/metrics.rs"]
mod metrics;
#[path = "scheduler/process_table.rs"]
mod process_table;
#[cfg(test)]
#[path = "scheduler/tests.rs"]
mod tests;
#[path = "scheduler/user_tasks.rs"]
mod user_tasks;
pub use user_tasks::{
    active_user_task_count, can_defer_address_space_reclaim, choose_user_task_cpu,
    copy_from_current_user, copy_to_current_user, current_user_process_id,
    defer_address_space_reclaim, exit_current_user_task, finish_exited_user_space,
    grow_current_user_heap_page, install_user_task, is_current_user_task,
    restore_deferred_address_space_reclaim, restore_exited_user_space, sleep_current_user_task,
    take_deferred_address_space_reclaim, take_exited_user_space, yield_current_user_task,
};
#[path = "scheduler/workers.rs"]
mod workers;

#[repr(C, align(16))]
struct FxState([u8; 512]);

struct Task {
    stack_top: usize,
    kernel_entry_stack_top: usize,
    fx_state: FxState,
    saved_stack_pointer: usize,
    entry: Option<fn() -> !>,
    address_space: Option<AddressSpace>,
    process_id: u64,
    user_entry: usize,
    user_stack: usize,
    user_argc: usize,
    user_argv: usize,
    user_heap_pages: usize,
    exit_status: i64,
    reclaim_deferred: bool,
    state: TaskState,
    wake_at: u64,
}

impl Task {
    const fn new() -> Self {
        Self {
            stack_top: 0,
            kernel_entry_stack_top: 0,
            fx_state: FxState([0; 512]),
            saved_stack_pointer: 0,
            entry: None,
            address_space: None,
            process_id: 0,
            user_entry: 0,
            user_stack: 0,
            user_argc: 0,
            user_argv: 0,
            user_heap_pages: 0,
            exit_status: 0,
            reclaim_deferred: false,
            state: TaskState::Empty,
            wake_at: 0,
        }
    }

    fn initialize(&mut self, entry: fn() -> !) {
        self.entry = Some(entry);
        self.state = TaskState::Ready;

        let initial_stack = (self.stack_top - 8 - 7 * core::mem::size_of::<usize>()) as *mut usize;
        unsafe {
            for index in 0..6 {
                initial_stack.add(index).write(0);
            }
            initial_stack
                .add(6)
                .write(task_bootstrap as *const () as usize);
        }
        self.saved_stack_pointer = initial_stack as usize;
    }
}

struct Scheduler {
    tasks: [Task; SCHEDULER_TASK_COUNT],
    deferred_reclaims: [Option<AddressSpace>; USER_TASK_COUNT],
    current: Option<usize>,
    cursor: usize,
    kernel_root_frame: u64,
    idle_stack_pointer: usize,
    idle_fx_state: FxState,
    default_fx_state: FxState,
    ticks: u64,
    initialized: bool,
}

impl Scheduler {
    const fn new() -> Self {
        Self {
            tasks: [const { Task::new() }; SCHEDULER_TASK_COUNT],
            deferred_reclaims: [const { None }; USER_TASK_COUNT],
            current: None,
            cursor: IDLE_SLOT,
            kernel_root_frame: 0,
            idle_stack_pointer: 0,
            idle_fx_state: FxState([0; 512]),
            default_fx_state: FxState([0; 512]),
            ticks: 0,
            initialized: false,
        }
    }
}

struct SchedulerSet(UnsafeCell<[Scheduler; CPU_COUNT]>);

// Each CPU owns one scheduler slot; local interrupts serialize that CPU's access.
unsafe impl Sync for SchedulerSet {}

static SCHEDULERS: SchedulerSet =
    SchedulerSet(UnsafeCell::new([const { Scheduler::new() }; CPU_COUNT]));
static SCHEDULER_LOCKS: [AtomicBool; CPU_COUNT] = [const { AtomicBool::new(false) }; CPU_COUNT];
static NEXT_USER_CPU: AtomicUsize = AtomicUsize::new(1);

struct SchedulerGuard {
    cpu_index: usize,
    interrupts_enabled: bool,
}

impl Deref for SchedulerGuard {
    type Target = Scheduler;

    fn deref(&self) -> &Self::Target {
        scheduler_for_cpu(self.cpu_index)
    }
}

impl DerefMut for SchedulerGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        scheduler_for_cpu(self.cpu_index)
    }
}

impl Drop for SchedulerGuard {
    fn drop(&mut self) {
        unlock_scheduler(self.cpu_index);
        restore_interrupts(self.interrupts_enabled);
    }
}

fn lock_scheduler(cpu_index: usize) -> Result<SchedulerGuard, Error> {
    if cpu_index >= CPU_COUNT {
        return Err(Error::InvalidCpu);
    }
    let interrupts_enabled = disable_interrupts();
    lock_scheduler_unchecked(cpu_index);
    Ok(SchedulerGuard {
        cpu_index,
        interrupts_enabled,
    })
}

fn lock_scheduler_unchecked(cpu_index: usize) {
    while SCHEDULER_LOCKS[cpu_index]
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
}

fn unlock_scheduler(cpu_index: usize) {
    SCHEDULER_LOCKS[cpu_index].store(false, Ordering::Release);
}

fn allocate_process(cpu_index: usize) -> Result<u64, Error> {
    process_table::allocate_process(cpu_index)
}

unsafe extern "C" {
    fn task_context_switch(
        old_stack_pointer: *mut usize,
        new_stack_pointer: usize,
        old_fx_state: *mut FxState,
        new_fx_state: *const FxState,
    );
}

pub fn user_processes() -> [Option<UserProcessInfo>; USER_PROCESS_TABLE_CAPACITY] {
    process_table::user_processes()
}

pub fn user_process_state(process_id: u64) -> Option<UserProcessState> {
    process_table::user_process_state(process_id)
}

pub fn take_process_exit_status(process_id: u64) -> Option<i64> {
    process_table::take_process_exit_status(process_id)
}

pub fn worker_ticks() -> [u64; KERNEL_TASK_COUNT] {
    metrics::worker_ticks()
}

pub fn cpu_ticks() -> [u64; CPU_COUNT] {
    metrics::cpu_ticks()
}

pub fn cpu_idle_ticks() -> [u64; CPU_COUNT] {
    metrics::cpu_idle_ticks()
}

pub fn cpu_worker_ticks() -> [[u64; KERNEL_TASK_COUNT]; CPU_COUNT] {
    metrics::cpu_worker_ticks()
}

pub fn heap_stress_results() -> (u64, u64) {
    metrics::heap_stress_results()
}

fn set_process_state(process_id: u64, state: UserProcessState) {
    process_table::set_process_state(process_id, state);
}

fn next_ready_slot(scheduler: &Scheduler, current_slot: usize) -> usize {
    for distance in 1..=SLOT_COUNT {
        let slot = (current_slot + distance) % SLOT_COUNT;
        if slot == IDLE_SLOT {
            return IDLE_SLOT;
        }
        if scheduler.tasks[slot].state == TaskState::Ready {
            return slot;
        }
    }
    IDLE_SLOT
}

fn scheduler_for_cpu(cpu_index: usize) -> &'static mut Scheduler {
    unsafe { &mut *core::ptr::addr_of_mut!((*SCHEDULERS.0.get())[cpu_index]) }
}

fn initialize_fx_states(scheduler: &mut Scheduler) {
    let mut previous_state = FxState([0; 512]);
    let mut default_state = FxState([0; 512]);
    unsafe {
        asm!("fxsave64 [{}]", in(reg) previous_state.0.as_mut_ptr(), options(nostack));
        asm!("fninit", options(nomem, nostack));
        asm!("fxsave64 [{}]", in(reg) default_state.0.as_mut_ptr(), options(nostack));
        asm!("fxrstor64 [{}]", in(reg) previous_state.0.as_ptr(), options(nostack));
    }
    scheduler.idle_fx_state.0.copy_from_slice(&default_state.0);
    scheduler
        .default_fx_state
        .0
        .copy_from_slice(&default_state.0);
    for task in &mut scheduler.tasks {
        task.fx_state.0.copy_from_slice(&default_state.0);
    }
}

fn task_bootstrap() -> ! {
    unsafe {
        asm!("sti", options(nomem, nostack));
    }
    let cpu_index = crate::smp::current_cpu_index();
    let entry = {
        let scheduler = lock_scheduler(cpu_index).unwrap_or_else(|_| crate::arch::x86_64::halt());
        scheduler
            .current
            .and_then(|index| scheduler.tasks[index].entry)
    };
    match entry {
        Some(entry) => entry(),
        None => crate::arch::x86_64::halt(),
    }
}

fn user_task_bootstrap() -> ! {
    let cpu_index = crate::smp::current_cpu_index();
    let context = {
        let scheduler = lock_scheduler(cpu_index).unwrap_or_else(|_| crate::arch::x86_64::halt());
        scheduler.current.and_then(|index| {
            let task = &scheduler.tasks[index];
            task.address_space.as_ref().map(|_| {
                (
                    task.user_entry,
                    task.user_stack,
                    task.user_argc,
                    task.user_argv,
                )
            })
        })
    };
    match context {
        Some((entry, stack, argc, argv)) => {
            crate::arch::x86_64::enter_user_task(entry, stack, argc, argv)
        }
        None => crate::arch::x86_64::halt(),
    }
}
