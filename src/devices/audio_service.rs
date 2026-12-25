use core::arch::asm;
use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use os_abi::{AUDIO_MAX_WRITE_BYTES, error as abi_error};

const PCM_FRAME_BYTES: usize = 4;
const MAX_CLIENTS: usize = 4;

struct Client {
    process_id: u64,
    handle: u64,
    samples: os_kernel::audio::PcmQueue,
}

impl Client {
    const EMPTY: Self = Self {
        process_id: 0,
        handle: 0,
        samples: os_kernel::audio::PcmQueue::new(),
    };

    fn reset(&mut self, process_id: u64, handle: u64) {
        self.process_id = process_id;
        self.handle = handle;
        self.samples.clear();
    }
}

struct State {
    device_available: bool,
    master_volume: u8,
    next_handle: u64,
    clients: [Client; MAX_CLIENTS],
}

impl State {
    const fn new() -> Self {
        Self {
            device_available: false,
            master_volume: 100,
            next_handle: 1,
            clients: [const { Client::EMPTY }; MAX_CLIENTS],
        }
    }
}

struct Service {
    locked: AtomicBool,
    state: UnsafeCell<State>,
}

unsafe impl Sync for Service {}

impl Service {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            state: UnsafeCell::new(State::new()),
        }
    }

    fn lock(&'static self) -> StateGuard {
        let interrupt_flags: u64;
        unsafe {
            asm!("pushfq", "pop {}", "cli", out(reg) interrupt_flags);
        }
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        StateGuard {
            service: self,
            state: unsafe { &mut *self.state.get() },
            restore_interrupts: interrupt_flags & (1 << 9) != 0,
        }
    }
}

struct StateGuard {
    service: &'static Service,
    state: &'static mut State,
    restore_interrupts: bool,
}

impl Deref for StateGuard {
    type Target = State;

    fn deref(&self) -> &Self::Target {
        self.state
    }
}

impl DerefMut for StateGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.state
    }
}

impl Drop for StateGuard {
    fn drop(&mut self) {
        self.service.locked.store(false, Ordering::Release);
        if self.restore_interrupts {
            unsafe {
                asm!("sti");
            }
        }
    }
}

static SERVICE: Service = Service::new();

pub(crate) fn set_device_available(available: bool) {
    SERVICE.lock().device_available = available;
}

pub(crate) fn device_available() -> bool {
    SERVICE.lock().device_available
}

pub(crate) fn master_volume() -> u8 {
    SERVICE.lock().master_volume
}

pub(crate) fn adjust_master_volume(delta: i8) {
    let mut state = SERVICE.lock();
    state.master_volume = if delta < 0 {
        state.master_volume.saturating_sub(delta.unsigned_abs())
    } else {
        state.master_volume.saturating_add(delta as u8).min(100)
    };
}

pub(crate) fn syscall_open() -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let mut state = SERVICE.lock();
    if !state.device_available {
        return errno(abi_error::NO_DEVICE);
    }
    let Some(slot) = state
        .clients
        .iter()
        .position(|client| client.process_id == 0)
    else {
        return errno(abi_error::TOO_MANY_OPEN_FILES);
    };
    let handle = state.next_handle;
    let Some(next_handle) = handle.checked_add(1) else {
        return errno(abi_error::TOO_MANY_OPEN_FILES);
    };
    state.next_handle = next_handle;
    state.clients[slot].reset(process_id, handle);
    handle
}

pub(crate) fn syscall_write(handle: u64, user_buffer: u64, length: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let Ok(byte_count) = usize::try_from(length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if byte_count == 0 || byte_count > AUDIO_MAX_WRITE_BYTES || byte_count % PCM_FRAME_BYTES != 0 {
        return errno(abi_error::INVALID_ARGUMENT);
    }

    let mut state = SERVICE.lock();
    if !state.device_available {
        return errno(abi_error::NO_DEVICE);
    }
    let Some(client) = state
        .clients
        .iter_mut()
        .find(|client| client.process_id == process_id && client.handle == handle)
    else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    let sample_count = byte_count / core::mem::size_of::<i16>();
    if client.samples.remaining_capacity() < sample_count {
        return errno(abi_error::NO_SPACE);
    }

    let mut input = [0; AUDIO_MAX_WRITE_BYTES];
    if crate::scheduler::copy_from_current_user(user_buffer, &mut input[..byte_count]).is_err() {
        return errno(abi_error::FAULT);
    }
    for sample_bytes in input[..byte_count].chunks_exact(2) {
        if !client
            .samples
            .push(i16::from_le_bytes([sample_bytes[0], sample_bytes[1]]))
        {
            return errno(abi_error::IO);
        }
    }
    byte_count as u64
}

pub(crate) fn syscall_close(handle: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let mut state = SERVICE.lock();
    let Some(client) = state
        .clients
        .iter_mut()
        .find(|client| client.process_id == process_id && client.handle == handle)
    else {
        return errno(abi_error::BAD_DESCRIPTOR);
    };
    client.reset(0, 0);
    0
}

pub(crate) fn close_process(process_id: u64) {
    let mut state = SERVICE.lock();
    for client in &mut state.clients {
        if client.process_id == process_id {
            client.reset(0, 0);
        }
    }
}

pub(crate) fn mix_period(output: &mut [i16]) {
    let mut state = SERVICE.lock();
    if !state.device_available {
        output.fill(0);
        return;
    }

    for sample in output {
        let mut mixed = 0i32;
        for client in &mut state.clients {
            if let Some(value) = client.samples.pop() {
                mixed += i32::from(value);
            }
        }
        let mixed = mixed.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        *sample = os_kernel::audio::apply_volume(mixed, state.master_volume);
    }
}

const fn errno(code: i64) -> u64 {
    code as u64
}
