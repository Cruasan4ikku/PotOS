#![no_std]
#![no_main]

use core::arch::asm;
use core::ffi::{c_char, c_int};
use core::mem::MaybeUninit;
use core::panic::PanicInfo;
use core::ptr;

use hello_user::doom::DoomPlatform;
use os_abi::{
    INPUT_EVENT_KEY_DOWN, INPUT_EVENT_KEY_UP, InputEvent, KEY_ALT, KEY_ARROW_DOWN, KEY_ARROW_LEFT,
    KEY_ARROW_RIGHT, KEY_ARROW_UP, KEY_BACKSPACE, KEY_CONTROL, KEY_ENTER, KEY_ESCAPE, KEY_SHIFT,
    KEY_TAB, syscall as abi_syscall,
};

const SCREEN_WIDTH: u32 = 640;
const SCREEN_HEIGHT: u32 = 400;
const SCREEN_PIXELS: usize = (SCREEN_WIDTH * SCREEN_HEIGHT) as usize;

static DOOM_ARG0: &[u8] = b"doom\0";
static mut DOOM_ARGV: [*mut c_char; 1] = [ptr::null_mut()];
static mut PLATFORM: MaybeUninit<DoomPlatform> = MaybeUninit::uninit();
static mut PLATFORM_READY: bool = false;

unsafe extern "C" {
    fn doomgeneric_Create(argc: c_int, argv: *mut *mut c_char);
    fn doomgeneric_Tick();
    static mut DG_ScreenBuffer: *mut u32;
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    unsafe {
        ptr::addr_of_mut!(DOOM_ARGV).write([DOOM_ARG0.as_ptr().cast_mut().cast()]);
        doomgeneric_Create(1, ptr::addr_of_mut!(DOOM_ARGV).cast());
        loop {
            doomgeneric_Tick();
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn DG_Init() {
    let platform = match DoomPlatform::open(SCREEN_WIDTH, SCREEN_HEIGHT) {
        Ok(platform) => platform,
        Err(_) => fatal(b"Doom: could not initialize graphics or input\r\n"),
    };
    unsafe {
        ptr::addr_of_mut!(PLATFORM).write(MaybeUninit::new(platform));
        ptr::addr_of_mut!(PLATFORM_READY).write(true);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn DG_DrawFrame() {
    let pixels = unsafe { ptr::addr_of_mut!(DG_ScreenBuffer).read() };
    if pixels.is_null() {
        fatal(b"Doom: screen buffer is unavailable\r\n");
    }
    let frame = unsafe { core::slice::from_raw_parts(pixels, SCREEN_PIXELS) };
    if platform().present_frame(frame).is_err() {
        fatal(b"Doom: frame presentation failed\r\n");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn DG_SleepMs(milliseconds: u32) {
    let ticks = u64::from(milliseconds.saturating_add(9) / 10);
    if ticks != 0 && DoomPlatform::sleep_ticks(ticks).is_err() {
        fatal(b"Doom: sleep syscall failed\r\n");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn DG_GetTicksMs() -> u32 {
    match DoomPlatform::clock_ticks() {
        Ok(ticks) => ticks.wrapping_mul(10) as u32,
        Err(_) => fatal(b"Doom: clock syscall failed\r\n"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn DG_GetKey(pressed: *mut c_int, key: *mut u8) -> c_int {
    if pressed.is_null() || key.is_null() {
        fatal(b"Doom: invalid key event output\r\n");
    }
    loop {
        let event = match platform().poll_event() {
            Ok(Some(event)) => event,
            Ok(None) => return 0,
            Err(_) => fatal(b"Doom: input event read failed\r\n"),
        };
        let Some(mapped_key) = map_key(event) else {
            continue;
        };
        unsafe {
            pressed.write(c_int::from(event.kind == INPUT_EVENT_KEY_DOWN));
            key.write(mapped_key);
        }
        return 1;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn DG_SetWindowTitle(_title: *const c_char) {}

fn map_key(event: InputEvent) -> Option<u8> {
    if event.kind != INPUT_EVENT_KEY_DOWN && event.kind != INPUT_EVENT_KEY_UP {
        return None;
    }
    let key = match event.code {
        KEY_ESCAPE => 27,
        KEY_ENTER => 13,
        KEY_TAB => 9,
        KEY_BACKSPACE => 0x7f,
        KEY_ARROW_LEFT => 0xac,
        KEY_ARROW_RIGHT => 0xae,
        KEY_ARROW_UP => 0xad,
        KEY_ARROW_DOWN => 0xaf,
        KEY_CONTROL => 0xa3,
        KEY_SHIFT => 0xb6,
        KEY_ALT => 0xb8,
        code if (0x20..=0x7e).contains(&code) => code as u8,
        _ => return None,
    };
    Some(key)
}

fn platform() -> &'static mut DoomPlatform {
    unsafe {
        if !ptr::addr_of!(PLATFORM_READY).read() {
            fatal(b"Doom: platform was not initialized\r\n");
        }
        ptr::addr_of_mut!(PLATFORM)
            .as_mut()
            .unwrap()
            .assume_init_mut()
    }
}

fn fatal(message: &[u8]) -> ! {
    write(message);
    terminate(1)
}

fn write(message: &[u8]) {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::WRITE => result,
            in("rdi") message.as_ptr() as u64,
            in("rsi") message.len() as u64,
            options(nostack)
        );
    }
    if result as i64 != message.len() as i64 {
        terminate(255);
    }
}

fn terminate(status: u64) -> ! {
    unsafe {
        asm!(
            "int 0x80",
            in("rax") abi_syscall::EXIT,
            in("rdi") status,
            options(noreturn, nostack)
        );
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    terminate(255)
}
