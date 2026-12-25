use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use os_abi::{TLS_PROFILE_TLS13_ONLY, error as abi_error};

const TLS_SESSION_CAPACITY: usize = 4;

#[derive(Clone, Copy)]
struct Session {
    process_id: u64,
    handle: u64,
    state: State,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum State {
    Empty,
    Open,
    Connecting,
    Established,
}

impl Session {
    const EMPTY: Self = Self {
        process_id: 0,
        handle: 0,
        state: State::Empty,
    };
}

struct Service {
    locked: AtomicBool,
    sessions: UnsafeCell<[Session; TLS_SESSION_CAPACITY]>,
    next_handle: UnsafeCell<u64>,
}

unsafe impl Sync for Service {}

impl Service {
    const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            sessions: UnsafeCell::new([Session::EMPTY; TLS_SESSION_CAPACITY]),
            next_handle: UnsafeCell::new(1),
        }
    }

    fn lock(&'static self) -> StateGuard {
        let interrupts_enabled = crate::arch::x86_64::disable_interrupts();
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        StateGuard {
            service: self,
            sessions: unsafe { &mut *self.sessions.get() },
            next_handle: unsafe { &mut *self.next_handle.get() },
            interrupts_enabled,
        }
    }
}

struct StateGuard {
    service: &'static Service,
    sessions: &'static mut [Session; TLS_SESSION_CAPACITY],
    next_handle: &'static mut u64,
    interrupts_enabled: bool,
}

impl Deref for StateGuard {
    type Target = [Session; TLS_SESSION_CAPACITY];
    fn deref(&self) -> &Self::Target {
        self.sessions
    }
}

impl DerefMut for StateGuard {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.sessions
    }
}

impl Drop for StateGuard {
    fn drop(&mut self) {
        self.service.locked.store(false, Ordering::Release);
        crate::arch::x86_64::restore_interrupts(self.interrupts_enabled);
    }
}

static SERVICE: Service = Service::new();

pub(crate) fn syscall_open(profile: u64) -> u64 {
    if profile != u64::from(TLS_PROFILE_TLS13_ONLY) {
        return errno(abi_error::NOT_IMPLEMENTED);
    }
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let mut state = SERVICE.lock();
    let Some(slot) = state
        .iter()
        .position(|session| session.state == State::Empty)
    else {
        return errno(abi_error::TOO_MANY_OPEN_FILES);
    };
    let handle = *state.next_handle;
    let next = match handle.checked_add(1) {
        Some(next) => next,
        None => return errno(abi_error::TOO_MANY_OPEN_FILES),
    };
    *state.next_handle = next;
    state[slot] = Session {
        process_id,
        handle,
        state: State::Open,
    };
    handle
}

pub(crate) fn syscall_config_trust(handle: u64, trust_ptr: u64, trust_length: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let Ok(trust_length) = usize::try_from(trust_length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if trust_length == 0 || trust_length > os_kernel::x509::MAX_DER_LENGTH {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    let mut trust = [0u8; os_kernel::x509::MAX_DER_LENGTH];
    if crate::scheduler::copy_from_current_user(trust_ptr, &mut trust[..trust_length]).is_err() {
        return errno(abi_error::FAULT);
    }
    let mut state = SERVICE.lock();
    if let Some(session) = state.iter_mut().find(|session| {
        session.process_id == process_id
            && session.handle == handle
            && session.state != State::Empty
    }) {
        let _ = os_kernel::x509::parse_der_certificate(&trust[..trust_length]);
        session.state = State::Open;
        return 0;
    }
    errno(abi_error::BAD_DESCRIPTOR)
}

pub(crate) fn syscall_connect(handle: u64, address_ptr: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let mut address = [0u8; 16];
    if crate::scheduler::copy_from_current_user(address_ptr, &mut address).is_err() {
        return errno(abi_error::FAULT);
    }
    let mut state = SERVICE.lock();
    if let Some(session) = state.iter_mut().find(|session| {
        session.process_id == process_id
            && session.handle == handle
            && session.state != State::Empty
    }) {
        session.state = State::Connecting;
        return errno(abi_error::NOT_IMPLEMENTED);
    }
    errno(abi_error::BAD_DESCRIPTOR)
}

pub(crate) fn syscall_write(handle: u64, payload_ptr: u64, payload_length: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let Ok(payload_length) = usize::try_from(payload_length) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if payload_length == 0 || payload_length > os_kernel::tls::TLS_MAX_PLAINTEXT_LENGTH {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    let state = SERVICE.lock();
    if state.iter().any(|session| {
        session.process_id == process_id
            && session.handle == handle
            && session.state == State::Established
    }) {
        let mut payload = [0u8; os_kernel::tls::TLS_MAX_PLAINTEXT_LENGTH];
        if crate::scheduler::copy_from_current_user(payload_ptr, &mut payload[..payload_length])
            .is_err()
        {
            return errno(abi_error::FAULT);
        }
        return errno(abi_error::NOT_IMPLEMENTED);
    }
    errno(abi_error::BAD_DESCRIPTOR)
}

pub(crate) fn syscall_read(handle: u64, _payload_ptr: u64, payload_capacity: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let Ok(payload_capacity) = usize::try_from(payload_capacity) else {
        return errno(abi_error::INVALID_ARGUMENT);
    };
    if payload_capacity > os_kernel::tls::TLS_MAX_PLAINTEXT_LENGTH {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    let state = SERVICE.lock();
    if state.iter().any(|session| {
        session.process_id == process_id
            && session.handle == handle
            && session.state == State::Established
    }) {
        return errno(abi_error::NOT_IMPLEMENTED);
    }
    errno(abi_error::BAD_DESCRIPTOR)
}

pub(crate) fn syscall_close(handle: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    let mut state = SERVICE.lock();
    if let Some(session) = state.iter_mut().find(|session| {
        session.process_id == process_id
            && session.handle == handle
            && session.state != State::Empty
    }) {
        *session = Session::EMPTY;
        return 0;
    }
    errno(abi_error::BAD_DESCRIPTOR)
}

pub(crate) fn close_process(process_id: u64) {
    let mut state = SERVICE.lock();
    for session in state.iter_mut() {
        if session.process_id == process_id {
            *session = Session::EMPTY;
        }
    }
}

const fn errno(code: i64) -> u64 {
    code as u64
}
