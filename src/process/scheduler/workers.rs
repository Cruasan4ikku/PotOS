use super::*;
use core::alloc::Layout;
use core::ptr;

pub(super) fn worker_one() -> ! {
    let cpu_index = crate::smp::current_cpu_index();
    stress_heap(cpu_index);
    loop {
        crate::shell::reap_exited_user_tasks(cpu_index);
        metrics::record_worker_tick(0, cpu_index);
        sleep_ticks(1);
    }
}

fn stress_heap(cpu_index: usize) {
    let cpu_count = crate::smp::scheduler_cpu_count();
    if cpu_count < 2 {
        return;
    }

    let layout = Layout::new::<[u64; 128]>();
    let allocation_count = (HEAP_STRESS_BYTES / cpu_count / layout.size())
        .max(1)
        .min(MAX_HEAP_STRESS_ALLOCATIONS);
    let expected = (cpu_index as u8).wrapping_add(1);
    let mut allocations = [ptr::null_mut(); MAX_HEAP_STRESS_ALLOCATIONS];
    let mut failures = 0;

    for allocation in allocations.iter_mut().take(allocation_count) {
        let pointer = os_kernel::heap::KERNEL_HEAP.allocate(layout);
        if pointer.is_null() {
            failures += 1;
            break;
        }
        unsafe {
            pointer.write_bytes(expected, layout.size());
        }
        *allocation = pointer;
    }

    for pointer in allocations.iter().take(allocation_count).copied() {
        if pointer.is_null() {
            continue;
        }
        let last_byte = unsafe { pointer.add(layout.size() - 1).read_volatile() };
        if unsafe { pointer.read_volatile() } != expected || last_byte != expected {
            failures += 1;
        }
        unsafe {
            os_kernel::heap::KERNEL_HEAP.deallocate(pointer, layout);
        }
    }

    metrics::record_heap_stress(failures);
}

pub(super) fn worker_two() -> ! {
    let cpu_index = crate::smp::current_cpu_index();
    let mut audio_service_failed = false;
    let mut network_service_failed = false;
    loop {
        metrics::record_worker_tick(1, cpu_index);
        if cpu_index == 0 && !audio_service_failed {
            if let Err(error) = crate::hda::service_playback() {
                crate::report_hda_error(error);
                audio_service_failed = true;
            }
        }
        if cpu_index == 0 && !network_service_failed {
            for _ in 0..crate::network_runtime::MAX_FRAMES_PER_WORKER_PASS {
                match crate::network_runtime::service_one() {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(error) => {
                        crate::report_network_runtime_error(error);
                        network_service_failed = true;
                        break;
                    }
                }
            }
        }
        sleep_ticks(1);
    }
}
