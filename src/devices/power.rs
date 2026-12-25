use core::arch::asm;

const QEMU_Q35_PM1_CONTROL: u16 = 0x0604;
const QEMU_Q35_SHUTDOWN: u16 = 0x2000;
const RESET_CONTROL: u16 = 0x0CF9;
const KEYBOARD_STATUS: u16 = 0x0064;

pub(crate) fn shutdown() -> ! {
    unsafe {
        asm!(
            "cli",
            "out dx, ax",
            in("dx") QEMU_Q35_PM1_CONTROL,
            in("ax") QEMU_Q35_SHUTDOWN,
            options(nomem, nostack)
        );
    }
    halt_forever()
}

pub(crate) fn reboot() -> ! {
    unsafe {
        asm!(
            "cli",
            "out dx, al",
            in("dx") RESET_CONTROL,
            in("al") 0x06u8,
            options(nomem, nostack)
        );
    }
    for _ in 0..100_000 {
        core::hint::spin_loop();
    }
    unsafe {
        asm!(
            "out dx, al",
            in("dx") KEYBOARD_STATUS,
            in("al") 0xFEu8,
            options(nomem, nostack)
        );
    }
    halt_forever()
}

fn halt_forever() -> ! {
    loop {
        unsafe {
            asm!("hlt", options(nomem, nostack));
        }
    }
}
