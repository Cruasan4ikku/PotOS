use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};

use os_kernel::event_queue::SpscQueue;

const COM1: u16 = 0x3F8;
const RX_CAPACITY: usize = 256;

static RX_BYTES: SpscQueue<RX_CAPACITY> = SpscQueue::new();
static INPUT_ERRORS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);
static OUTPUT_LOCKED: AtomicBool = AtomicBool::new(false);

pub fn initialize() {
    unsafe {
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x80);
        outb(COM1, 0x03);
        outb(COM1 + 1, 0x00);
        outb(COM1 + 3, 0x03);
        outb(COM1 + 2, 0xC7);
        outb(COM1 + 4, 0x0B);
    }
}

pub fn enable_receive_interrupt() {
    unsafe {
        outb(COM1 + 1, 0x01);
    }
}

pub fn handle_interrupt() {
    for _ in 0..32 {
        let interrupt_id = unsafe { inb(COM1 + 2) };
        if interrupt_id & 0x01 != 0 {
            return;
        }

        match (interrupt_id >> 1) & 0x07 {
            0x02 | 0x0C => drain_receive_fifo(),
            0x06 => {
                let line_status = unsafe { inb(COM1 + 5) };
                if line_status & 0x1E != 0 {
                    INPUT_ERRORS.fetch_add(1, Ordering::Relaxed);
                }
                if line_status & 0x01 != 0 {
                    enqueue_input(unsafe { inb(COM1) });
                }
            }
            0x00 => {
                let _ = unsafe { inb(COM1 + 6) };
            }
            _ => {
                let _ = unsafe { inb(COM1 + 5) };
            }
        }
    }
}

pub struct Writer {
    interrupts_enabled: bool,
}

impl Writer {
    pub fn write_str(&mut self, message: &str) {
        self.write_bytes(message.as_bytes());
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            write_byte_unlocked(*byte);
        }
    }

    pub fn write_byte(&mut self, byte: u8) {
        write_byte_unlocked(byte);
    }

    pub fn write_decimal(&mut self, mut value: u64) {
        let mut buffer = [0; 20];
        let mut index = buffer.len();

        if value == 0 {
            index -= 1;
            buffer[index] = b'0';
        } else {
            while value > 0 {
                index -= 1;
                buffer[index] = b'0' + (value % 10) as u8;
                value /= 10;
            }
        }
        self.write_bytes(&buffer[index..]);
    }

    pub fn write_hex(&mut self, value: u64) {
        const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
        let mut buffer = [0; 18];
        buffer[..2].copy_from_slice(b"0x");
        let mut started = false;
        let mut index = 2;
        for shift in (0..16).rev() {
            let digit = ((value >> (shift * 4)) & 0xF) as usize;
            if digit != 0 || started || shift == 0 {
                buffer[index] = DIGITS[digit];
                index += 1;
                started = true;
            }
        }
        self.write_bytes(&buffer[..index]);
    }
}

impl core::fmt::Write for Writer {
    fn write_str(&mut self, message: &str) -> core::fmt::Result {
        Writer::write_str(self, message);
        Ok(())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        OUTPUT_LOCKED.store(false, Ordering::Release);
        restore_interrupts(self.interrupts_enabled);
    }
}

pub fn writer() -> Writer {
    Writer {
        interrupts_enabled: lock_output(),
    }
}

pub fn write_str(message: &str) {
    writer().write_str(message);
}

pub fn write_bytes(bytes: &[u8]) {
    writer().write_bytes(bytes);
}

pub fn write_decimal(value: u64) {
    writer().write_decimal(value);
}

pub fn write_hex(value: u64) {
    writer().write_hex(value);
}

pub fn try_read_byte() -> Option<u8> {
    RX_BYTES.pop().map(|byte| byte as u8)
}

pub fn take_dropped_bytes() -> u64 {
    RX_BYTES.take_dropped()
}

pub fn take_input_errors() -> u64 {
    INPUT_ERRORS.swap(0, Ordering::Relaxed)
}

fn drain_receive_fifo() {
    for _ in 0..64 {
        if unsafe { inb(COM1 + 5) } & 0x01 == 0 {
            break;
        }
        enqueue_input(unsafe { inb(COM1) });
    }
}

fn enqueue_input(byte: u8) {
    RX_BYTES.push(u64::from(byte));
}

pub fn write_byte(byte: u8) {
    writer().write_byte(byte);
}

fn write_byte_unlocked(byte: u8) {
    let mut retries = 1_000_000;
    while retries > 0 {
        if unsafe { inb(COM1 + 5) } & 0x20 != 0 {
            unsafe { outb(COM1, byte) };
            return;
        }
        retries -= 1;
        core::hint::spin_loop();
    }
}

fn lock_output() -> bool {
    let flags: u64;
    unsafe {
        asm!("pushfq", "pop {}", "cli", out(reg) flags, options(nomem));
    }
    while OUTPUT_LOCKED
        .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    flags & (1 << 9) != 0
}

fn restore_interrupts(enabled: bool) {
    if enabled {
        unsafe {
            asm!("sti", options(nomem, nostack));
        }
    }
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
