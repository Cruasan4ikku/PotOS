use core::sync::atomic::{AtomicU64, Ordering};

use os_abi::{
    INPUT_EVENT_KEY_DOWN, INPUT_EVENT_KEY_UP, INPUT_EVENT_POINTER, InputEvent, KEY_ALT,
    KEY_ARROW_DOWN, KEY_ARROW_LEFT, KEY_ARROW_RIGHT, KEY_ARROW_UP, KEY_BACKSPACE, KEY_CONTROL,
    KEY_ENTER, KEY_ESCAPE, KEY_SHIFT, KEY_TAB, error as abi_error,
};
use os_kernel::event_queue::SpscQueue;

use crate::{keyboard, mouse};

const EVENT_CAPACITY: usize = 64;

static EVENTS: SpscQueue<EVENT_CAPACITY> = SpscQueue::new();
static OWNER_PROCESS: AtomicU64 = AtomicU64::new(0);
static OWNER_HANDLE: AtomicU64 = AtomicU64::new(0);
static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);
static DROPPED_EVENTS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn syscall_open() -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    if OWNER_PROCESS
        .compare_exchange(0, process_id, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return errno(abi_error::BUSY);
    }

    let handle = match NEXT_HANDLE.try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
        next.checked_add(1)
    }) {
        Ok(handle) => handle,
        Err(_) => {
            OWNER_PROCESS.store(0, Ordering::Release);
            return errno(abi_error::TOO_MANY_OPEN_FILES);
        }
    };

    clear_events();
    OWNER_HANDLE.store(handle, Ordering::Release);
    handle
}

pub(crate) fn syscall_read_event(handle: u64, user_output: u64, output_capacity: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    if !owns_handle(process_id, handle) {
        return errno(abi_error::BAD_DESCRIPTOR);
    }
    if output_capacity < core::mem::size_of::<InputEvent>() as u64 {
        return errno(abi_error::INVALID_ARGUMENT);
    }
    if DROPPED_EVENTS.swap(0, Ordering::AcqRel) != 0 {
        return errno(abi_error::EVENT_OVERFLOW);
    }

    let Some(packed) = EVENTS.peek() else {
        return 0;
    };
    let event = unpack_event(packed);
    let mut bytes = [0; core::mem::size_of::<InputEvent>()];
    bytes[0..4].copy_from_slice(&event.kind.to_le_bytes());
    bytes[4..8].copy_from_slice(&event.code.to_le_bytes());
    bytes[8..12].copy_from_slice(&event.value.to_le_bytes());
    bytes[12..16].copy_from_slice(&event.value2.to_le_bytes());
    if crate::scheduler::copy_to_current_user(user_output, &bytes).is_err() {
        return errno(abi_error::FAULT);
    }
    if EVENTS.pop() != Some(packed) {
        return errno(abi_error::IO);
    }
    1
}

pub(crate) fn syscall_close(handle: u64) -> u64 {
    let Some(process_id) = crate::scheduler::current_user_process_id() else {
        return errno(abi_error::FAULT);
    };
    if !owns_handle(process_id, handle) {
        return errno(abi_error::BAD_DESCRIPTOR);
    }
    release_owner();
    0
}

pub(crate) fn route_keyboard_event(event: keyboard::Event) -> bool {
    if OWNER_PROCESS.load(Ordering::Acquire) == 0 {
        return false;
    }
    let code = match event.key {
        keyboard::Key::Tab => KEY_TAB,
        keyboard::Key::ArrowUp => KEY_ARROW_UP,
        keyboard::Key::ArrowDown => KEY_ARROW_DOWN,
        keyboard::Key::ArrowLeft => KEY_ARROW_LEFT,
        keyboard::Key::ArrowRight => KEY_ARROW_RIGHT,
        keyboard::Key::Enter => KEY_ENTER,
        keyboard::Key::Backspace => KEY_BACKSPACE,
        keyboard::Key::Escape => KEY_ESCAPE,
        keyboard::Key::Control => KEY_CONTROL,
        keyboard::Key::Shift => KEY_SHIFT,
        keyboard::Key::Alt => KEY_ALT,
        keyboard::Key::Character(byte) => u32::from(byte),
    };
    enqueue_event(InputEvent {
        kind: if event.pressed {
            INPUT_EVENT_KEY_DOWN
        } else {
            INPUT_EVENT_KEY_UP
        },
        code,
        value: if event.pressed { 1 } else { 0 },
        value2: 0,
    });
    true
}

pub(crate) fn route_pointer(event: mouse::Event) -> bool {
    if OWNER_PROCESS.load(Ordering::Acquire) == 0 {
        return false;
    }
    enqueue_event(InputEvent {
        kind: INPUT_EVENT_POINTER,
        code: u32::from(event.buttons),
        value: i32::from(event.delta_x),
        value2: i32::from(event.delta_y),
    });
    true
}

pub(crate) fn close_process(process_id: u64) {
    if OWNER_PROCESS.load(Ordering::Acquire) == process_id {
        release_owner();
    }
}

fn owns_handle(process_id: u64, handle: u64) -> bool {
    handle != 0
        && OWNER_PROCESS.load(Ordering::Acquire) == process_id
        && OWNER_HANDLE.load(Ordering::Acquire) == handle
}

fn release_owner() {
    OWNER_HANDLE.store(0, Ordering::Release);
    OWNER_PROCESS.store(0, Ordering::Release);
    clear_events();
}

fn clear_events() {
    while EVENTS.pop().is_some() {}
    DROPPED_EVENTS.store(0, Ordering::Release);
}

fn enqueue_event(event: InputEvent) {
    let packed = (u64::from(event.kind & 0xFF) << 56)
        | (u64::from(event.code & 0xFFFF) << 40)
        | (u64::from(event.value as u16) << 24)
        | (u64::from(event.value2 as u16) << 8);
    if !EVENTS.push(packed) {
        DROPPED_EVENTS.fetch_add(1, Ordering::Relaxed);
    }
}

fn unpack_event(packed: u64) -> InputEvent {
    InputEvent {
        kind: ((packed >> 56) & 0xFF) as u32,
        code: ((packed >> 40) & 0xFFFF) as u32,
        value: ((packed >> 24) as u16 as i16) as i32,
        value2: ((packed >> 8) as u16 as i16) as i32,
    }
}

const fn errno(code: i64) -> u64 {
    code as u64
}
