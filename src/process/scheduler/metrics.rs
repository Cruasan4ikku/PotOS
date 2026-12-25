use core::sync::atomic::{AtomicU64, Ordering};

use super::{CPU_COUNT, KERNEL_TASK_COUNT};

// Per-CPU counters let the shell verify that each local scheduler receives ticks.
static CPU_TICKS: [AtomicU64; CPU_COUNT] = [const { AtomicU64::new(0) }; CPU_COUNT];
static CPU_IDLE_TICKS: [AtomicU64; CPU_COUNT] = [const { AtomicU64::new(0) }; CPU_COUNT];
static WORKER_TICKS: [AtomicU64; KERNEL_TASK_COUNT] =
    [const { AtomicU64::new(0) }; KERNEL_TASK_COUNT];
static CPU_WORKER_TICKS: [AtomicU64; CPU_COUNT * KERNEL_TASK_COUNT] =
    [const { AtomicU64::new(0) }; CPU_COUNT * KERNEL_TASK_COUNT];
static HEAP_STRESS_CPUS: AtomicU64 = AtomicU64::new(0);
static HEAP_STRESS_FAILURES: AtomicU64 = AtomicU64::new(0);

pub(super) fn record_cpu_tick(cpu_index: usize, ticks: u64) {
    CPU_TICKS[cpu_index].store(ticks, Ordering::Relaxed);
}

pub(super) fn record_cpu_idle_tick(cpu_index: usize) {
    CPU_IDLE_TICKS[cpu_index].fetch_add(1, Ordering::Relaxed);
}

pub(super) fn record_worker_tick(worker_index: usize, cpu_index: usize) {
    WORKER_TICKS[worker_index].fetch_add(1, Ordering::Relaxed);
    CPU_WORKER_TICKS[cpu_index * KERNEL_TASK_COUNT + worker_index].fetch_add(1, Ordering::Relaxed);
}

pub(super) fn record_heap_stress(failures: u64) {
    HEAP_STRESS_FAILURES.fetch_add(failures, Ordering::Relaxed);
    HEAP_STRESS_CPUS.fetch_add(1, Ordering::Relaxed);
}

pub(super) fn worker_ticks() -> [u64; KERNEL_TASK_COUNT] {
    core::array::from_fn(|index| WORKER_TICKS[index].load(Ordering::Relaxed))
}

pub(super) fn cpu_ticks() -> [u64; CPU_COUNT] {
    core::array::from_fn(|index| CPU_TICKS[index].load(Ordering::Relaxed))
}

pub(super) fn cpu_idle_ticks() -> [u64; CPU_COUNT] {
    core::array::from_fn(|index| CPU_IDLE_TICKS[index].load(Ordering::Relaxed))
}

pub(super) fn cpu_worker_ticks() -> [[u64; KERNEL_TASK_COUNT]; CPU_COUNT] {
    core::array::from_fn(|cpu| {
        core::array::from_fn(|worker| {
            CPU_WORKER_TICKS[cpu * KERNEL_TASK_COUNT + worker].load(Ordering::Relaxed)
        })
    })
}

pub(super) fn heap_stress_results() -> (u64, u64) {
    (
        HEAP_STRESS_CPUS.load(Ordering::Relaxed),
        HEAP_STRESS_FAILURES.load(Ordering::Relaxed),
    )
}
