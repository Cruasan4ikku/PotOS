use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};

use os_kernel::event_queue::SpscQueue;

const DATA_PORT: u16 = 0x60;
const STATUS_PORT: u16 = 0x64;
const EVENT_CAPACITY: usize = 64;

const TAB_EVENT: u16 = 1;
const UP_EVENT: u16 = 2;
const DOWN_EVENT: u16 = 3;
const ENTER_EVENT: u16 = 4;
const BACKSPACE_EVENT: u16 = 5;
const ESCAPE_EVENT: u16 = 6;
const LEFT_EVENT: u16 = 7;
const RIGHT_EVENT: u16 = 8;
const CONTROL_EVENT: u16 = 9;
const SHIFT_EVENT: u16 = 10;
const ALT_EVENT: u16 = 11;
const CHARACTER_EVENT: u16 = 0x100;
const RELEASE_EVENT: u16 = 0x8000;

static EXTENDED_PREFIX: AtomicBool = AtomicBool::new(false);
static EVENTS: SpscQueue<EVENT_CAPACITY> = SpscQueue::new();

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Tab,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Enter,
    Backspace,
    Escape,
    Control,
    Shift,
    Alt,
    Character(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event {
    pub key: Key,
    pub pressed: bool,
}

pub fn handle_interrupt() {
    let status = unsafe { inb(STATUS_PORT) };
    if status & 0x01 == 0 || status & 0x20 != 0 {
        return;
    }

    let scancode = unsafe { inb(DATA_PORT) };
    if scancode == 0xE0 {
        EXTENDED_PREFIX.store(true, Ordering::Relaxed);
        return;
    }

    let extended = EXTENDED_PREFIX.swap(false, Ordering::Relaxed);
    let pressed = scancode & 0x80 == 0;
    let code = scancode & 0x7F;

    let event = match (extended, code) {
        (false, 0x0F) => TAB_EVENT,
        (true, 0x48) => UP_EVENT,
        (true, 0x50) => DOWN_EVENT,
        (true, 0x4B) => LEFT_EVENT,
        (true, 0x4D) => RIGHT_EVENT,
        (false, 0x1C) => ENTER_EVENT,
        (false, 0x0E) => BACKSPACE_EVENT,
        (false, 0x01) => ESCAPE_EVENT,
        (_, 0x1D) => CONTROL_EVENT,
        (false, 0x2A | 0x36) => SHIFT_EVENT,
        (_, 0x38) => ALT_EVENT,
        (false, code) => match character(code) {
            Some(byte) => CHARACTER_EVENT | u16::from(byte),
            None => return,
        },
        _ => return,
    };
    enqueue(if pressed {
        event
    } else {
        event | RELEASE_EVENT
    });
}

pub fn poll_event() -> Option<Event> {
    let packed = EVENTS.pop()? as u16;
    let pressed = packed & RELEASE_EVENT == 0;
    let code = packed & !RELEASE_EVENT;
    let key = match code {
        TAB_EVENT => Key::Tab,
        UP_EVENT => Key::ArrowUp,
        DOWN_EVENT => Key::ArrowDown,
        LEFT_EVENT => Key::ArrowLeft,
        RIGHT_EVENT => Key::ArrowRight,
        ENTER_EVENT => Key::Enter,
        BACKSPACE_EVENT => Key::Backspace,
        ESCAPE_EVENT => Key::Escape,
        CONTROL_EVENT => Key::Control,
        SHIFT_EVENT => Key::Shift,
        ALT_EVENT => Key::Alt,
        code if code & CHARACTER_EVENT != 0 => Key::Character(code as u8),
        _ => return None,
    };
    Some(Event { key, pressed })
}

pub fn take_dropped_events() -> u64 {
    EVENTS.take_dropped()
}

fn enqueue(event: u16) {
    EVENTS.push(u64::from(event));
}

fn character(scancode: u8) -> Option<u8> {
    let character = match scancode {
        0x02..=0x0A => b'1' + scancode - 0x02,
        0x0B => b'0',
        0x10 => b'q',
        0x11 => b'w',
        0x12 => b'e',
        0x13 => b'r',
        0x14 => b't',
        0x15 => b'y',
        0x16 => b'u',
        0x17 => b'i',
        0x18 => b'o',
        0x19 => b'p',
        0x1E => b'a',
        0x1F => b's',
        0x20 => b'd',
        0x21 => b'f',
        0x22 => b'g',
        0x23 => b'h',
        0x24 => b'j',
        0x25 => b'k',
        0x26 => b'l',
        0x2C => b'z',
        0x2D => b'x',
        0x2E => b'c',
        0x2F => b'v',
        0x30 => b'b',
        0x31 => b'n',
        0x32 => b'm',
        0x39 => b' ',
        _ => return None,
    };
    Some(character)
}

unsafe fn inb(port: u16) -> u8 {
    let value: u8;
    unsafe {
        asm!(
            "in al, dx",
            in("dx") port,
            out("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }
    value
}
