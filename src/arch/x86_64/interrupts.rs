use core::arch::asm;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::acpi::Madt;
use crate::memory::{FrameAllocator, PAGE_SIZE};
use crate::paging::{self, PageFlags, PageTableManager};
use crate::serial;

use super::exceptions::install_gate;
use super::io::{halt, outb, read_msr, write_msr};

#[path = "interrupts/dispatch.rs"]
mod dispatch;
#[path = "interrupts/tlb.rs"]
mod tlb;
use tlb::TLB_SHOOTDOWN_VECTOR;

unsafe extern "C" {
    fn irq_stub_32();
    fn irq_stub_33();
    fn irq_stub_34();
    fn irq_stub_35();
    fn irq_stub_36();
    fn irq_stub_37();
    fn irq_stub_38();
    fn irq_stub_39();
    fn irq_stub_40();
    fn irq_stub_41();
    fn irq_stub_42();
    fn irq_stub_43();
    fn irq_stub_44();
    fn irq_stub_45();
    fn irq_stub_46();
    fn irq_stub_47();
    fn irq_stub_48();
    fn irq_stub_49();
    fn irq_stub_255();
}

const IRQ_VECTOR_BASE: u8 = 32;
const APIC_SPURIOUS_VECTOR: u8 = 255;
const APIC_BASE_MSR: u32 = 0x1B;
const APIC_BASE_ENABLE: u64 = 1 << 11;
const APIC_BASE_X2APIC: u64 = 1 << 10;
const X2APIC_MSR_BASE: u32 = 0x800;
const X2APIC_ICR_MSR: u32 = X2APIC_MSR_BASE + 0x30;
const APIC_ADDRESS_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const IOAPIC_REG_SELECT: usize = 0;
const IOAPIC_REG_WINDOW: usize = 0x10;
const IOAPIC_REG_VERSION: u8 = 1;
const IOAPIC_REG_REDIRECTION_BASE: u8 = 0x10;
const IOAPIC_MASKED: u32 = 1 << 16;
const MAX_APIC_ROUTES: usize = 4;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InterruptController {
    Apic { x2apic: bool },
    Pic,
    PicFallback(ApicError),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApicError {
    CpuUnsupported,
    X2ApicUnsupported,
    InvalidLocalApicAddress,
    InvalidIoApicAddress,
    MissingIoApic,
    InvalidOverrideFlags,
    MissingIoApicRoute,
    OverlappingIoApicRanges,
    Paging(paging::Error),
    RollbackFailed,
    #[cfg(feature = "qemu-apic-rollback-test")]
    InjectedFailure,
}

#[derive(Clone, Copy)]
struct IoApicState {
    virtual_base: u64,
    gsi_base: u32,
    redirection_count: u32,
}

#[derive(Clone, Copy)]
struct ApicRoute {
    io_apic_base: u64,
    redirection_register: u8,
    low: u32,
    high: u32,
}

struct ApicSetup {
    local_apic_virtual_base: u64,
    local_apic_physical_base: u64,
    x2apic: bool,
    routes: [ApicRoute; MAX_APIC_ROUTES],
    route_count: usize,
}

pub(super) static TIMER_TICKS: AtomicU64 = AtomicU64::new(0);
pub(super) static LOCAL_APIC_VIRTUAL_BASE: AtomicU64 = AtomicU64::new(0);
static LOCAL_APIC_PHYSICAL_BASE: AtomicU64 = AtomicU64::new(0);
pub(super) static LOCAL_APIC_ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) static LOCAL_APIC_X2APIC: AtomicBool = AtomicBool::new(false);

pub fn initialize_interrupts(
    mouse_enabled: bool,
    madt: Option<&Madt>,
    allocator: &mut FrameAllocator<'_, '_>,
    hhdm_offset: u64,
) -> InterruptController {
    let code_selector: u16;
    unsafe {
        asm!(
            "mov {0:x}, cs",
            out(reg) code_selector,
            options(nomem, nostack, preserves_flags)
        );
    }

    unsafe {
        install_gate(32, irq_stub_32, code_selector);
        install_gate(33, irq_stub_33, code_selector);
        install_gate(34, irq_stub_34, code_selector);
        install_gate(35, irq_stub_35, code_selector);
        install_gate(36, irq_stub_36, code_selector);
        install_gate(37, irq_stub_37, code_selector);
        install_gate(38, irq_stub_38, code_selector);
        install_gate(39, irq_stub_39, code_selector);
        install_gate(40, irq_stub_40, code_selector);
        install_gate(41, irq_stub_41, code_selector);
        install_gate(42, irq_stub_42, code_selector);
        install_gate(43, irq_stub_43, code_selector);
        install_gate(44, irq_stub_44, code_selector);
        install_gate(45, irq_stub_45, code_selector);
        install_gate(46, irq_stub_46, code_selector);
        install_gate(47, irq_stub_47, code_selector);
        install_gate(48, irq_stub_48, code_selector);
        install_gate(49, irq_stub_49, code_selector);
        install_gate(255, irq_stub_255, code_selector);
    }

    mask_pic();
    let controller = match madt {
        Some(madt) => match prepare_apic(madt, allocator, hhdm_offset, mouse_enabled) {
            Ok(setup) => {
                initialize_pit();
                serial::enable_receive_interrupt();
                let x2apic = setup.x2apic;
                activate_apic(setup);
                InterruptController::Apic { x2apic }
            }
            Err(error) => {
                if error == ApicError::RollbackFailed {
                    serial::write_str("APIC: setup rollback failed; halting\r\n");
                    halt();
                }
                LOCAL_APIC_ACTIVE.store(false, Ordering::Release);
                LOCAL_APIC_VIRTUAL_BASE.store(0, Ordering::Release);
                LOCAL_APIC_PHYSICAL_BASE.store(0, Ordering::Release);
                LOCAL_APIC_X2APIC.store(false, Ordering::Release);
                initialize_pic(mouse_enabled);
                initialize_pit();
                serial::enable_receive_interrupt();
                InterruptController::PicFallback(error)
            }
        },
        None => {
            LOCAL_APIC_ACTIVE.store(false, Ordering::Release);
            LOCAL_APIC_VIRTUAL_BASE.store(0, Ordering::Release);
            LOCAL_APIC_PHYSICAL_BASE.store(0, Ordering::Release);
            LOCAL_APIC_X2APIC.store(false, Ordering::Release);
            initialize_pic(mouse_enabled);
            initialize_pit();
            serial::enable_receive_interrupt();
            InterruptController::Pic
        }
    };

    controller
}

fn mask_pic() {
    unsafe {
        outb(0x21, 0xFF);
        outb(0xA1, 0xFF);
    }
}

fn prepare_apic(
    madt: &Madt,
    allocator: &mut FrameAllocator<'_, '_>,
    hhdm_offset: u64,
    mouse_enabled: bool,
) -> Result<ApicSetup, ApicError> {
    if madt.io_apic_count == 0 || madt.io_apic_count > madt.io_apics.len() {
        return Err(ApicError::MissingIoApic);
    }
    if madt.override_count > madt.overrides.len() {
        return Err(ApicError::InvalidOverrideFlags);
    }
    if madt.local_apic_address == 0
        || madt.local_apic_address & (PAGE_SIZE - 1) != 0
        || madt.local_apic_address & !APIC_ADDRESS_MASK != 0
    {
        return Err(ApicError::InvalidLocalApicAddress);
    }
    for io_apic in &madt.io_apics[..madt.io_apic_count] {
        if io_apic.physical_address == 0
            || u64::from(io_apic.physical_address) & (PAGE_SIZE - 1) != 0
        {
            return Err(ApicError::InvalidIoApicAddress);
        }
    }

    let features = core::arch::x86_64::__cpuid(1);
    if features.edx & (1 << 9) == 0 {
        return Err(ApicError::CpuUnsupported);
    }
    let apic_base = read_msr(APIC_BASE_MSR);
    let x2apic_enabled = apic_base & APIC_BASE_X2APIC != 0;
    let x2apic_supported = features.ecx & (1 << 21) != 0;
    if x2apic_enabled && !x2apic_supported {
        return Err(ApicError::X2ApicUnsupported);
    }
    let current_local_apic_address = apic_base & APIC_ADDRESS_MASK;
    if x2apic_enabled && current_local_apic_address != madt.local_apic_address {
        return Err(ApicError::InvalidLocalApicAddress);
    }
    let x2apic = x2apic_enabled
        || (x2apic_supported && current_local_apic_address == madt.local_apic_address);

    let mut manager = PageTableManager::new(allocator, hhdm_offset).map_err(ApicError::Paging)?;
    let mut mapped_pages = [(0u64, 0u64); 5];
    let mut mapped_page_count = 0;
    let result = (|| {
        let local_apic_virtual_base = if x2apic {
            0
        } else {
            let virtual_base = manager
                .first_free_virtual_page()
                .map_err(ApicError::Paging)?;
            manager
                .map_page(virtual_base, madt.local_apic_address, PageFlags::Device)
                .map_err(ApicError::Paging)?;
            mapped_pages[mapped_page_count] = (virtual_base, madt.local_apic_address);
            mapped_page_count += 1;
            virtual_base
        };

        let mut io_apics = [IoApicState {
            virtual_base: 0,
            gsi_base: 0,
            redirection_count: 0,
        }; 4];
        for (index, io_apic) in madt.io_apics[..madt.io_apic_count].iter().enumerate() {
            let physical_address = u64::from(io_apic.physical_address);
            let virtual_base = manager
                .first_free_virtual_page()
                .map_err(ApicError::Paging)?;
            manager
                .map_page(virtual_base, physical_address, PageFlags::Device)
                .map_err(ApicError::Paging)?;
            mapped_pages[mapped_page_count] = (virtual_base, physical_address);
            mapped_page_count += 1;
            let version = unsafe { ioapic_read(virtual_base, IOAPIC_REG_VERSION) };
            let redirection_count = ((version >> 16) & 0xFF) + 1;
            if redirection_count == 0 || redirection_count > 120 {
                return Err(ApicError::InvalidIoApicAddress);
            }
            let range_end = io_apic
                .global_interrupt_base
                .checked_add(redirection_count)
                .ok_or(ApicError::InvalidIoApicAddress)?;
            for previous in &io_apics[..index] {
                let previous_end = previous
                    .gsi_base
                    .checked_add(previous.redirection_count)
                    .ok_or(ApicError::InvalidIoApicAddress)?;
                if io_apic.global_interrupt_base < previous_end && previous.gsi_base < range_end {
                    return Err(ApicError::OverlappingIoApicRanges);
                }
            }
            io_apics[index] = IoApicState {
                virtual_base,
                gsi_base: io_apic.global_interrupt_base,
                redirection_count,
            };
            for pin in 0..redirection_count {
                let register = IOAPIC_REG_REDIRECTION_BASE + (pin as u8 * 2);
                unsafe {
                    ioapic_write(virtual_base, register, IOAPIC_MASKED);
                    ioapic_write(virtual_base, register + 1, 0);
                }
            }
        }

        let irq_vectors = [
            (0u8, IRQ_VECTOR_BASE),
            (1, IRQ_VECTOR_BASE + 1),
            (4, IRQ_VECTOR_BASE + 4),
            (12, IRQ_VECTOR_BASE + 12),
        ];
        let route_count = if mouse_enabled { 4 } else { 3 };
        let mut routes = [ApicRoute {
            io_apic_base: 0,
            redirection_register: 0,
            low: 0,
            high: 0,
        }; MAX_APIC_ROUTES];

        for (index, (irq, vector)) in irq_vectors[..route_count].iter().enumerate() {
            let (gsi, active_low, level_triggered) = resolve_isa_irq(madt, *irq)?;
            let io_apic = io_apics[..madt.io_apic_count]
                .iter()
                .find(|io_apic| {
                    gsi >= io_apic.gsi_base && gsi < io_apic.gsi_base + io_apic.redirection_count
                })
                .ok_or(ApicError::MissingIoApicRoute)?;
            let pin = gsi - io_apic.gsi_base;
            let register = IOAPIC_REG_REDIRECTION_BASE + (pin as u8 * 2);
            if routes[..index].iter().any(|route| {
                route.io_apic_base == io_apic.virtual_base && route.redirection_register == register
            }) {
                return Err(ApicError::MissingIoApicRoute);
            }
            routes[index] = ApicRoute {
                io_apic_base: io_apic.virtual_base,
                redirection_register: register,
                low: u32::from(*vector)
                    | if active_low { 1 << 13 } else { 0 }
                    | if level_triggered { 1 << 15 } else { 0 }
                    | IOAPIC_MASKED,
                high: 0,
            };
        }

        let new_apic_base = (apic_base & !APIC_ADDRESS_MASK)
            | madt.local_apic_address
            | APIC_BASE_ENABLE
            | if x2apic { APIC_BASE_X2APIC } else { 0 };
        write_msr(APIC_BASE_MSR, new_apic_base);
        let enabled_apic_base = read_msr(APIC_BASE_MSR);
        if enabled_apic_base & APIC_BASE_ENABLE == 0
            || enabled_apic_base & APIC_ADDRESS_MASK != madt.local_apic_address
            || (enabled_apic_base & APIC_BASE_X2APIC != 0) != x2apic
        {
            return Err(ApicError::CpuUnsupported);
        }

        #[cfg(feature = "qemu-apic-rollback-test")]
        let injected_failure = Some(ApicError::InjectedFailure);
        #[cfg(not(feature = "qemu-apic-rollback-test"))]
        let injected_failure: Option<ApicError> = None;
        if let Some(error) = injected_failure {
            return Err(error);
        }

        let id_register = unsafe { local_apic_read_mode(local_apic_virtual_base, x2apic, 0x20) };
        let local_apic_id = if x2apic {
            id_register
        } else {
            id_register >> 24
        };
        if local_apic_id > u32::from(u8::MAX) {
            return Err(ApicError::X2ApicUnsupported);
        }
        for route in &mut routes[..route_count] {
            route.high = local_apic_id << 24;
            unsafe {
                ioapic_write(
                    route.io_apic_base,
                    route.redirection_register + 1,
                    route.high,
                );
                ioapic_write(route.io_apic_base, route.redirection_register, route.low);
            }
        }

        Ok(ApicSetup {
            local_apic_virtual_base,
            local_apic_physical_base: madt.local_apic_address,
            x2apic,
            routes,
            route_count,
        })
    })();

    if let Err(error) = result {
        write_msr(APIC_BASE_MSR, apic_base);
        let mut rollback_failed = read_msr(APIC_BASE_MSR) != apic_base;
        #[cfg(feature = "qemu-apic-rollback-failure-test")]
        let skipped_mapping = mapped_page_count.checked_sub(1);
        #[cfg(not(feature = "qemu-apic-rollback-failure-test"))]
        let skipped_mapping: Option<usize> = None;
        for (index, (virtual_address, physical_address)) in
            mapped_pages[..mapped_page_count].iter().enumerate().rev()
        {
            if skipped_mapping == Some(index) {
                rollback_failed = true;
                continue;
            }
            match manager.unmap_page(*virtual_address) {
                Ok(Some(unmapped)) if unmapped == *physical_address => {}
                _ => rollback_failed = true,
            }
        }
        #[cfg(feature = "qemu-apic-rollback-test")]
        if error == ApicError::InjectedFailure && !rollback_failed {
            serial::write_str("APIC test: MMIO mappings and APIC_BASE rollback passed\r\n");
        }
        return Err(if rollback_failed {
            ApicError::RollbackFailed
        } else {
            error
        });
    }

    result
}

fn resolve_isa_irq(madt: &Madt, irq: u8) -> Result<(u32, bool, bool), ApicError> {
    let mut gsi = u32::from(irq);
    let mut flags = 0;
    if let Some(override_entry) = madt.overrides[..madt.override_count]
        .iter()
        .find(|entry| entry.bus == 0 && entry.source == irq)
    {
        gsi = override_entry.global_interrupt;
        flags = override_entry.flags;
    }
    if flags & !0xF != 0 {
        return Err(ApicError::InvalidOverrideFlags);
    }
    let active_low = match flags & 0b11 {
        0 | 1 => false,
        3 => true,
        _ => return Err(ApicError::InvalidOverrideFlags),
    };
    let level_triggered = match (flags >> 2) & 0b11 {
        0 | 1 => false,
        3 => true,
        _ => return Err(ApicError::InvalidOverrideFlags),
    };
    Ok((gsi, active_low, level_triggered))
}

fn activate_apic(setup: ApicSetup) {
    unsafe {
        local_apic_write_mode(setup.local_apic_virtual_base, setup.x2apic, 0x80, 0);
        local_apic_write_mode(setup.local_apic_virtual_base, setup.x2apic, 0xB0, 0);
        for offset in [0x320, 0x330, 0x340, 0x350, 0x360, 0x370] {
            local_apic_write_mode(setup.local_apic_virtual_base, setup.x2apic, offset, 1 << 16);
        }
        local_apic_write_mode(
            setup.local_apic_virtual_base,
            setup.x2apic,
            0xF0,
            (1 << 8) | u32::from(APIC_SPURIOUS_VECTOR),
        );
    }
    LOCAL_APIC_VIRTUAL_BASE.store(setup.local_apic_virtual_base, Ordering::Release);
    LOCAL_APIC_PHYSICAL_BASE.store(setup.local_apic_physical_base, Ordering::Release);
    LOCAL_APIC_X2APIC.store(setup.x2apic, Ordering::Release);
    LOCAL_APIC_ACTIVE.store(true, Ordering::Release);
    paging::set_tlb_shootdown_handler(tlb::tlb_shootdown);
    set_imcr_apic_mode();
    for route in &setup.routes[..setup.route_count] {
        unsafe {
            ioapic_write(
                route.io_apic_base,
                route.redirection_register + 1,
                route.high,
            );
            ioapic_write(
                route.io_apic_base,
                route.redirection_register,
                route.low & !IOAPIC_MASKED,
            );
        }
    }
}

unsafe fn ioapic_read(base: u64, register: u8) -> u32 {
    let base = base as *mut u32;
    unsafe {
        core::ptr::write_volatile(
            base.add(IOAPIC_REG_SELECT / size_of::<u32>()),
            u32::from(register),
        );
        core::ptr::read_volatile(base.add(IOAPIC_REG_WINDOW / size_of::<u32>()))
    }
}

unsafe fn ioapic_write(base: u64, register: u8, value: u32) {
    let base = base as *mut u32;
    unsafe {
        core::ptr::write_volatile(
            base.add(IOAPIC_REG_SELECT / size_of::<u32>()),
            u32::from(register),
        );
        core::ptr::write_volatile(base.add(IOAPIC_REG_WINDOW / size_of::<u32>()), value);
    }
}

pub(super) unsafe fn local_apic_read(base: u64, offset: usize) -> u32 {
    unsafe { core::ptr::read_volatile((base as *const u32).add(offset / size_of::<u32>())) }
}

pub(super) unsafe fn local_apic_write(base: u64, offset: usize, value: u32) {
    unsafe {
        core::ptr::write_volatile((base as *mut u32).add(offset / size_of::<u32>()), value);
    }
}

unsafe fn local_apic_read_mode(base: u64, x2apic: bool, offset: usize) -> u32 {
    if x2apic {
        read_msr(X2APIC_MSR_BASE + (offset / 16) as u32) as u32
    } else {
        unsafe { local_apic_read(base, offset) }
    }
}

pub(super) unsafe fn local_apic_write_mode(base: u64, x2apic: bool, offset: usize, value: u32) {
    if x2apic {
        write_msr(X2APIC_MSR_BASE + (offset / 16) as u32, u64::from(value));
    } else {
        unsafe {
            local_apic_write(base, offset, value);
        }
    }
}

fn set_imcr_apic_mode() {
    unsafe {
        outb(0x22, 0x70);
        outb(0x23, 0x01);
    }
}

pub fn enable_interrupts() {
    unsafe {
        asm!("sti", options(nomem, nostack));
    }
}

pub(crate) fn disable_interrupts() -> bool {
    let flags: u64;
    unsafe {
        asm!("pushfq", "pop {}", out(reg) flags, options(nomem, preserves_flags));
        asm!("cli", options(nomem, nostack));
    }
    flags & (1 << 9) != 0
}

pub(crate) fn restore_interrupts(enabled: bool) {
    if enabled {
        enable_interrupts();
    }
}

pub fn wait_for_interrupt() {
    unsafe {
        asm!("sti", "hlt", options(nomem, nostack));
    }
}

pub fn timer_ticks() -> u64 {
    TIMER_TICKS.load(Ordering::Relaxed)
}

pub fn tlb_shootdown_counts() -> (u64, u64) {
    tlb::counts()
}
pub fn current_local_apic_id() -> Option<u32> {
    if !LOCAL_APIC_ACTIVE.load(Ordering::Acquire) {
        return None;
    }

    let local_apic = LOCAL_APIC_VIRTUAL_BASE.load(Ordering::Relaxed);
    let x2apic = LOCAL_APIC_X2APIC.load(Ordering::Relaxed);
    let id = unsafe { local_apic_read_mode(local_apic, x2apic, 0x20) };
    Some(if x2apic { id } else { id >> 24 })
}

pub fn initialize_secondary_local_apic() -> bool {
    if !LOCAL_APIC_ACTIVE.load(Ordering::Acquire) {
        return false;
    }

    let physical_base = LOCAL_APIC_PHYSICAL_BASE.load(Ordering::Relaxed);
    let virtual_base = LOCAL_APIC_VIRTUAL_BASE.load(Ordering::Relaxed);
    let x2apic = LOCAL_APIC_X2APIC.load(Ordering::Relaxed);
    let current_base = read_msr(APIC_BASE_MSR);
    let configured_base = (current_base & !(APIC_ADDRESS_MASK | APIC_BASE_X2APIC))
        | physical_base
        | APIC_BASE_ENABLE
        | if x2apic { APIC_BASE_X2APIC } else { 0 };
    write_msr(APIC_BASE_MSR, configured_base);

    let enabled_base = read_msr(APIC_BASE_MSR);
    if enabled_base & APIC_BASE_ENABLE == 0
        || enabled_base & APIC_ADDRESS_MASK != physical_base
        || (enabled_base & APIC_BASE_X2APIC != 0) != x2apic
    {
        return false;
    }

    unsafe {
        local_apic_write_mode(virtual_base, x2apic, 0x80, 0);
        local_apic_write_mode(virtual_base, x2apic, 0xB0, 0);
        for offset in [0x320, 0x330, 0x340, 0x350, 0x360, 0x370] {
            local_apic_write_mode(virtual_base, x2apic, offset, 1 << 16);
        }
        local_apic_write_mode(
            virtual_base,
            x2apic,
            0xF0,
            (1 << 8) | u32::from(APIC_SPURIOUS_VECTOR),
        );
    }
    true
}

fn initialize_pic(mouse_enabled: bool) {
    unsafe {
        outb(0x21, 0xFF);
        outb(0xA1, 0xFF);
        outb(0x20, 0x11);
        io_wait();
        outb(0xA0, 0x11);
        io_wait();
        outb(0x21, 0x20);
        io_wait();
        outb(0xA1, 0x28);
        io_wait();
        outb(0x21, 0x04);
        io_wait();
        outb(0xA1, 0x02);
        io_wait();
        outb(0x21, 0x01);
        io_wait();
        outb(0xA1, 0x01);
        io_wait();

        outb(0x21, 0xE8);
        outb(0xA1, if mouse_enabled { 0xEF } else { 0xFF });
    }
}

fn initialize_pit() {
    const PIT_INPUT_HZ: u32 = 1_193_182;
    const TARGET_HZ: u32 = 100;
    let divisor = (PIT_INPUT_HZ / TARGET_HZ) as u16;

    unsafe {
        outb(0x43, 0x36);
        outb(0x40, divisor as u8);
        outb(0x40, (divisor >> 8) as u8);
    }
}

fn io_wait() {
    unsafe {
        outb(0x80, 0);
    }
}
