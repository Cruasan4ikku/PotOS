use core::arch::asm;
use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use os_kernel::event_queue::SpscQueue;

const DATA_PORT: u16 = 0x60;
const STATUS_PORT: u16 = 0x64;
const WAIT_LIMIT: usize = 100_000;
const EVENT_CAPACITY: usize = 64;
const CONFIG_AUXILIARY_INTERRUPT: u8 = 1 << 1;
const CONFIG_AUXILIARY_CLOCK_DISABLE: u8 = 1 << 5;

pub struct Mouse;

static PACKET: [AtomicU8; 3] = [const { AtomicU8::new(0) }; 3];
static PACKET_LENGTH: AtomicUsize = AtomicUsize::new(0);
static BUTTONS: AtomicU8 = AtomicU8::new(0);
static EVENTS: SpscQueue<EVENT_CAPACITY> = SpscQueue::new();

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    ControllerTimeout,
    DeviceTimeout,
    DeviceRejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event {
    pub delta_x: i16,
    pub delta_y: i16,
    pub pressed_buttons: u8,
    pub buttons: u8,
}

impl Mouse {
    pub fn initialize() -> Result<Self, Error> {
        wait_for_input_empty()?;
        unsafe {
            outb(STATUS_PORT, 0xA8);
        }

        wait_for_input_empty()?;
        unsafe {
            outb(STATUS_PORT, 0x20);
        }
        let mut controller_config = wait_for_output_full()?;
        controller_config |= CONFIG_AUXILIARY_INTERRUPT;
        controller_config &= !CONFIG_AUXILIARY_CLOCK_DISABLE;
        wait_for_input_empty()?;
        unsafe {
            outb(STATUS_PORT, 0x60);
        }
        wait_for_input_empty()?;
        unsafe {
            outb(DATA_PORT, controller_config);
        }

        send_mouse_command(0xF6)?;
        send_mouse_command(0xE6)?;
        send_mouse_command(0xE8)?;
        send_mouse_command(0x03)?;
        send_mouse_command(0xF3)?;
        send_mouse_command(100)?;
        send_mouse_command(0xF4)?;

        PACKET_LENGTH.store(0, Ordering::Relaxed);
        BUTTONS.store(0, Ordering::Relaxed);
        Ok(Self)
    }

    pub fn poll_event(&mut self) -> Option<Event> {
        let packed = EVENTS.pop()?;
        Some(Event {
            delta_x: packed as u16 as i16,
            delta_y: (packed >> 16) as u16 as i16,
            pressed_buttons: (packed >> 32) as u8,
            buttons: (packed >> 40) as u8,
        })
    }
}

fn send_mouse_command(command: u8) -> Result<(), Error> {
    wait_for_input_empty()?;
    unsafe {
        outb(STATUS_PORT, 0xD4);
    }
    wait_for_input_empty()?;
    unsafe {
        outb(DATA_PORT, command);
    }

    for _ in 0..WAIT_LIMIT {
        let status = unsafe { inb(STATUS_PORT) };
        if status & 0x01 != 0 {
            let response = unsafe { inb(DATA_PORT) };
            if status & 0x20 != 0 {
                if response == 0xFA {
                    return Ok(());
                }
                return Err(Error::DeviceRejected);
            }
        }
        core::hint::spin_loop();
    }
    Err(Error::DeviceTimeout)
}

fn wait_for_output_full() -> Result<u8, Error> {
    for _ in 0..WAIT_LIMIT {
        let status = unsafe { inb(STATUS_PORT) };
        if status & 0x01 != 0 && status & 0x20 == 0 {
            return Ok(unsafe { inb(DATA_PORT) });
        }
        core::hint::spin_loop();
    }
    Err(Error::ControllerTimeout)
}

pub fn handle_interrupt() {
    let status = unsafe { inb(STATUS_PORT) };
    if status & 0x01 == 0 || status & 0x20 == 0 {
        return;
    }

    let byte = unsafe { inb(DATA_PORT) };
    let packet_length = PACKET_LENGTH.load(Ordering::Relaxed);
    if packet_length == 0 && byte & 0x08 == 0 {
        return;
    }

    PACKET[packet_length].store(byte, Ordering::Relaxed);
    let next_length = packet_length + 1;
    if next_length < PACKET.len() {
        PACKET_LENGTH.store(next_length, Ordering::Relaxed);
        return;
    }
    PACKET_LENGTH.store(0, Ordering::Relaxed);

    let packet_flags = PACKET[0].load(Ordering::Relaxed);
    let buttons = packet_flags & 0x07;
    let previous_buttons = BUTTONS.swap(buttons, Ordering::Relaxed);
    let pressed_buttons = buttons & !previous_buttons;
    let overflow = packet_flags & 0xC0 != 0;
    let (delta_x, delta_y) = if overflow {
        (0, 0)
    } else {
        (
            i16::from(PACKET[1].load(Ordering::Relaxed) as i8),
            -i16::from(PACKET[2].load(Ordering::Relaxed) as i8),
        )
    };

    if delta_x != 0 || delta_y != 0 || buttons != previous_buttons {
        enqueue(Event {
            delta_x,
            delta_y,
            pressed_buttons,
            buttons,
        });
    }
}

pub fn take_dropped_events() -> u64 {
    EVENTS.take_dropped()
}

fn enqueue(event: Event) {
    let packed = u64::from(event.delta_x as u16)
        | (u64::from(event.delta_y as u16) << 16)
        | (u64::from(event.pressed_buttons) << 32)
        | (u64::from(event.buttons) << 40);
    EVENTS.push(packed);
}

fn wait_for_input_empty() -> Result<(), Error> {
    for _ in 0..WAIT_LIMIT {
        if unsafe { inb(STATUS_PORT) } & 0x02 == 0 {
            return Ok(());
        }
        core::hint::spin_loop();
    }

    Err(Error::ControllerTimeout)
}

unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!(
            "out dx, al",
            in("dx") port,
            in("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }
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
