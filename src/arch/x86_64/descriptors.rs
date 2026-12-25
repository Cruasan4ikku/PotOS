use core::arch::asm;
use core::cell::UnsafeCell;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use super::assembly::{
    KERNEL_CODE_SELECTOR, KERNEL_DATA_SELECTOR, PRIVILEGE_STACK_SIZE, TSS_SELECTOR,
};

unsafe extern "C" {
    fn load_gdt(
        descriptor: *const DescriptorTablePointer,
        code_selector: u16,
        data_selector: u16,
        tss_selector: u16,
    );
}

#[repr(C, packed)]
pub(super) struct DescriptorTablePointer {
    pub(super) limit: u16,
    pub(super) base: u64,
}

#[repr(C, packed)]
struct TaskStateSegment {
    reserved0: u32,
    rsp: [u64; 3],
    reserved1: u64,
    ist: [u64; 7],
    reserved2: u64,
    reserved3: u16,
    io_map_base: u16,
}

impl TaskStateSegment {
    const fn new() -> Self {
        Self {
            reserved0: 0,
            rsp: [0; 3],
            reserved1: 0,
            ist: [0; 7],
            reserved2: 0,
            reserved3: 0,
            io_map_base: size_of::<Self>() as u16,
        }
    }
}

#[repr(align(16))]
struct PrivilegeStack([u8; PRIVILEGE_STACK_SIZE]);

struct CpuDescriptorTables {
    gdt: UnsafeCell<[u64; 7]>,
    tss: UnsafeCell<TaskStateSegment>,
    privilege_stack: PrivilegeStack,
    double_fault_stack: PrivilegeStack,
    guarded_privilege_stack_top: AtomicU64,
    initialized: AtomicBool,
}

impl CpuDescriptorTables {
    const fn new() -> Self {
        Self {
            gdt: UnsafeCell::new([0; 7]),
            tss: UnsafeCell::new(TaskStateSegment::new()),
            privilege_stack: PrivilegeStack([0; PRIVILEGE_STACK_SIZE]),
            double_fault_stack: PrivilegeStack([0; PRIVILEGE_STACK_SIZE]),
            guarded_privilege_stack_top: AtomicU64::new(0),
            initialized: AtomicBool::new(false),
        }
    }
}

// Each CPU initializes and loads only its own slot; the tables stay stable afterward.
unsafe impl Sync for CpuDescriptorTables {}

static CPU_DESCRIPTOR_TABLES: [CpuDescriptorTables; crate::smp::MAX_CPU_COUNT] =
    [const { CpuDescriptorTables::new() }; crate::smp::MAX_CPU_COUNT];
static DESCRIPTOR_CPU_COUNT: AtomicUsize = AtomicUsize::new(0);
static KERNEL_ENTRY_STACK_UPDATES: [AtomicU64; crate::smp::MAX_CPU_COUNT] =
    [const { AtomicU64::new(0) }; crate::smp::MAX_CPU_COUNT];
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DescriptorTableError {
    InvalidCpu,
    AlreadyInitialized,
    NotInitialized,
    InvalidStack,
    VerificationFailed,
}

pub fn initialize_descriptor_tables(cpu_index: usize) -> Result<(), DescriptorTableError> {
    let Some(tables) = CPU_DESCRIPTOR_TABLES.get(cpu_index) else {
        return Err(DescriptorTableError::InvalidCpu);
    };
    if tables
        .initialized
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(DescriptorTableError::AlreadyInitialized);
    }

    let gdt = tables.gdt.get().cast::<u64>();
    let tss = tables.tss.get();
    let privilege_stack_top =
        unsafe { tables.privilege_stack.0.as_ptr().add(PRIVILEGE_STACK_SIZE) as u64 };
    let double_fault_stack_top = unsafe {
        tables
            .double_fault_stack
            .0
            .as_ptr()
            .add(PRIVILEGE_STACK_SIZE) as u64
    };
    unsafe {
        core::ptr::write(gdt.add(0), 0);
        core::ptr::write(gdt.add(1), 0x00AF_9A00_0000_FFFF);
        core::ptr::write(gdt.add(2), 0x00CF_9200_0000_FFFF);
        core::ptr::write(gdt.add(3), 0x00CF_F200_0000_FFFF);
        core::ptr::write(gdt.add(4), 0x00AF_FA00_0000_FFFF);

        core::ptr::write(tss, TaskStateSegment::new());
        core::ptr::addr_of_mut!((*tss).rsp[0]).write_unaligned(privilege_stack_top);
        core::ptr::addr_of_mut!((*tss).ist[0]).write_unaligned(double_fault_stack_top);
        core::ptr::write(gdt.add(5), tss_descriptor_low(tss as u64));
        core::ptr::write(gdt.add(6), (tss as u64) >> 32);
    }

    let descriptor = DescriptorTablePointer {
        limit: (size_of::<[u64; 7]>() - 1) as u16,
        base: gdt as u64,
    };
    unsafe {
        load_gdt(
            &descriptor,
            KERNEL_CODE_SELECTOR,
            KERNEL_DATA_SELECTOR,
            TSS_SELECTOR,
        );
    }

    let code_selector: u16;
    let data_selector: u16;
    let task_selector: u16;
    unsafe {
        asm!(
            "mov {code:x}, cs",
            "mov {data:x}, ss",
            "str {task:x}",
            code = out(reg) code_selector,
            data = out(reg) data_selector,
            task = out(reg) task_selector,
            options(nomem, nostack, preserves_flags)
        );
    }
    let active_stack_top = unsafe { core::ptr::addr_of!((*tss).rsp[0]).read_unaligned() };
    let active_double_fault_stack_top =
        unsafe { core::ptr::addr_of!((*tss).ist[0]).read_unaligned() };
    if code_selector != KERNEL_CODE_SELECTOR
        || data_selector != KERNEL_DATA_SELECTOR
        || task_selector != TSS_SELECTOR
        || active_stack_top != privilege_stack_top
        || active_double_fault_stack_top != double_fault_stack_top
        || size_of::<TaskStateSegment>() != 104
    {
        return Err(DescriptorTableError::VerificationFailed);
    }

    DESCRIPTOR_CPU_COUNT.fetch_add(1, Ordering::Release);
    Ok(())
}

pub fn descriptor_cpu_count() -> usize {
    DESCRIPTOR_CPU_COUNT.load(Ordering::Acquire)
}

pub fn set_kernel_entry_stack(
    cpu_index: usize,
    stack_top: usize,
) -> Result<(), DescriptorTableError> {
    if stack_top & 0xF != 0 || !is_canonical_address(stack_top as u64) {
        return Err(DescriptorTableError::InvalidStack);
    }
    update_kernel_entry_stack(cpu_index, stack_top as u64)
}

pub fn reset_kernel_entry_stack(cpu_index: usize) -> Result<(), DescriptorTableError> {
    let Some(tables) = CPU_DESCRIPTOR_TABLES.get(cpu_index) else {
        return Err(DescriptorTableError::InvalidCpu);
    };
    let stack_top = tables.guarded_privilege_stack_top.load(Ordering::Acquire) as usize;
    let stack_top = if stack_top == 0 {
        unsafe { tables.privilege_stack.0.as_ptr().add(PRIVILEGE_STACK_SIZE) as usize }
    } else {
        stack_top
    };
    update_kernel_entry_stack(cpu_index, stack_top as u64)
}

pub fn use_guarded_tss_stacks(
    cpu_index: usize,
    privilege_stack_top: usize,
    double_fault_stack_top: usize,
) -> Result<(), DescriptorTableError> {
    let Some(tables) = CPU_DESCRIPTOR_TABLES.get(cpu_index) else {
        return Err(DescriptorTableError::InvalidCpu);
    };
    if privilege_stack_top & 0xF != 0
        || double_fault_stack_top & 0xF != 0
        || !is_canonical_address(privilege_stack_top as u64)
        || !is_canonical_address(double_fault_stack_top as u64)
    {
        return Err(DescriptorTableError::InvalidStack);
    }
    if !tables.initialized.load(Ordering::Acquire) {
        return Err(DescriptorTableError::NotInitialized);
    }

    let tss = tables.tss.get();
    unsafe {
        core::ptr::addr_of_mut!((*tss).rsp[0]).write_unaligned(privilege_stack_top as u64);
        core::ptr::addr_of_mut!((*tss).ist[0]).write_unaligned(double_fault_stack_top as u64);
        if core::ptr::addr_of!((*tss).rsp[0]).read_unaligned() != privilege_stack_top as u64
            || core::ptr::addr_of!((*tss).ist[0]).read_unaligned() != double_fault_stack_top as u64
        {
            return Err(DescriptorTableError::VerificationFailed);
        }
    }
    tables
        .guarded_privilege_stack_top
        .store(privilege_stack_top as u64, Ordering::Release);
    Ok(())
}

pub fn kernel_entry_stack_updates(cpu_index: usize) -> u64 {
    KERNEL_ENTRY_STACK_UPDATES
        .get(cpu_index)
        .map_or(0, |count| count.load(Ordering::Relaxed))
}

fn update_kernel_entry_stack(cpu_index: usize, stack_top: u64) -> Result<(), DescriptorTableError> {
    let Some(tables) = CPU_DESCRIPTOR_TABLES.get(cpu_index) else {
        return Err(DescriptorTableError::InvalidCpu);
    };
    if !tables.initialized.load(Ordering::Acquire) {
        return Err(DescriptorTableError::NotInitialized);
    }

    let tss = tables.tss.get();
    unsafe {
        core::ptr::addr_of_mut!((*tss).rsp[0]).write_unaligned(stack_top);
        if core::ptr::addr_of!((*tss).rsp[0]).read_unaligned() != stack_top {
            return Err(DescriptorTableError::VerificationFailed);
        }
    }
    KERNEL_ENTRY_STACK_UPDATES[cpu_index].fetch_add(1, Ordering::Relaxed);
    Ok(())
}

fn tss_descriptor_low(base: u64) -> u64 {
    let limit = (size_of::<TaskStateSegment>() - 1) as u64;
    (limit & 0xFFFF)
        | ((base & 0xFFFF) << 16)
        | (((base >> 16) & 0xFF) << 32)
        | (0x89 << 40)
        | (((limit >> 16) & 0xF) << 48)
        | (((base >> 24) & 0xFF) << 56)
}

fn is_canonical_address(address: u64) -> bool {
    matches!(address >> 47, 0 | 0x1_FFFF)
}

#[inline(never)]
pub fn initialize_fpu_on_current_cpu() {
    let mut cr0: u64;
    let mut cr4: u64;
    unsafe {
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack, preserves_flags));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));

        cr0 &= !((1 << 2) | (1 << 3));
        cr0 |= (1 << 1) | (1 << 5);
        cr4 |= (1 << 9) | (1 << 10);

        asm!("mov cr0, {}", in(reg) cr0, options(nomem, nostack, preserves_flags));
        asm!("mov cr4, {}", in(reg) cr4, options(nomem, nostack, preserves_flags));
        asm!("fninit", options(nomem, nostack));
    }
}
