use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use super::io::{disable_interrupts, restore_interrupts};
use super::{Error, USER_PROCESS_TABLE_CAPACITY, UserProcessInfo, UserProcessState};

const USER_PROCESS_ID_START: u64 = 1;

#[derive(Clone, Copy)]
struct ProcessRecord {
    pid: u64,
    cpu_index: usize,
    state: Option<UserProcessState>,
}

impl ProcessRecord {
    const EMPTY: Self = Self {
        pid: 0,
        cpu_index: 0,
        state: None,
    };
}

struct ProcessTable {
    locked: AtomicBool,
    records: UnsafeCell<[ProcessRecord; USER_PROCESS_TABLE_CAPACITY]>,
    next_process_id: UnsafeCell<u64>,
}

unsafe impl Sync for ProcessTable {}

impl ProcessTable {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            records: UnsafeCell::new([ProcessRecord::EMPTY; USER_PROCESS_TABLE_CAPACITY]),
            next_process_id: UnsafeCell::new(USER_PROCESS_ID_START),
        }
    }

    fn lock(&'static self) -> ProcessTableGuard {
        let interrupts_enabled = disable_interrupts();
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        ProcessTableGuard {
            table: self,
            interrupts_enabled,
        }
    }
}

struct ProcessTableGuard {
    table: &'static ProcessTable,
    interrupts_enabled: bool,
}

impl Deref for ProcessTableGuard {
    type Target = [ProcessRecord; USER_PROCESS_TABLE_CAPACITY];

    fn deref(&self) -> &Self::Target {
        unsafe { &*self.table.records.get() }
    }
}

impl DerefMut for ProcessTableGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { &mut *self.table.records.get() }
    }
}

impl ProcessTableGuard {
    fn next_process_id(&mut self) -> &mut u64 {
        unsafe { &mut *self.table.next_process_id.get() }
    }
}

impl Drop for ProcessTableGuard {
    fn drop(&mut self) {
        self.table.locked.store(false, Ordering::Release);
        restore_interrupts(self.interrupts_enabled);
    }
}

static USER_PROCESSES: ProcessTable = ProcessTable::new();

pub(super) fn allocate_process(cpu_index: usize) -> Result<u64, Error> {
    let mut processes = USER_PROCESSES.lock();
    let Some(slot) = processes.iter().position(|record| record.state.is_none()) else {
        return Err(Error::ProcessTableFull);
    };
    let process_id = *processes.next_process_id();
    let Some(next_process_id) = process_id.checked_add(1) else {
        return Err(Error::ProcessIdExhausted);
    };
    *processes.next_process_id() = next_process_id;
    processes[slot] = ProcessRecord {
        pid: process_id,
        cpu_index,
        state: Some(UserProcessState::Ready),
    };
    Ok(process_id)
}

pub(super) fn user_processes() -> [Option<UserProcessInfo>; USER_PROCESS_TABLE_CAPACITY] {
    let mut processes = [None; USER_PROCESS_TABLE_CAPACITY];
    for (index, record) in USER_PROCESSES.lock().iter().enumerate() {
        if let Some(state) = record.state {
            processes[index] = Some(UserProcessInfo {
                pid: record.pid,
                cpu_index: record.cpu_index,
                state,
            });
        }
    }
    processes
}

pub(super) fn user_process_state(process_id: u64) -> Option<UserProcessState> {
    USER_PROCESSES
        .lock()
        .iter()
        .find(|record| record.pid == process_id)
        .and_then(|record| record.state)
}

pub(super) fn take_process_exit_status(process_id: u64) -> Option<i64> {
    let mut processes = USER_PROCESSES.lock();
    processes
        .iter_mut()
        .find(|record| record.pid == process_id)
        .and_then(|record| match record.state {
            Some(UserProcessState::Exited(status)) => {
                *record = ProcessRecord::EMPTY;
                Some(status)
            }
            _ => None,
        })
}

pub(super) fn set_process_state(process_id: u64, state: UserProcessState) {
    if process_id == 0 {
        return;
    }

    let mut processes = USER_PROCESSES.lock();
    if let Some(record) = processes.iter_mut().find(|record| record.pid == process_id) {
        record.state = Some(state);
    }
}
