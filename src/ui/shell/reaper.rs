use super::*;

pub(crate) fn reap_exited_user_tasks(cpu_index: usize) {
    while let Some((slot_index, mut address_space)) =
        crate::scheduler::take_deferred_address_space_reclaim(cpu_index)
    {
        match memory::with_global_allocator(|allocator| address_space.destroy(allocator)) {
            Ok(Ok(true)) => {
                serial::write_str("Process: deferred address-space cleanup completed\r\n");
            }
            Ok(Ok(false)) => {
                if crate::scheduler::restore_deferred_address_space_reclaim(
                    cpu_index,
                    slot_index,
                    address_space,
                )
                .is_err()
                {
                    serial::write_str("Process: failed to retain deferred address space\r\n");
                    arch::x86_64::halt();
                }
                return;
            }
            Ok(Err(_)) => {
                if crate::scheduler::restore_deferred_address_space_reclaim(
                    cpu_index,
                    slot_index,
                    address_space,
                )
                .is_err()
                {
                    serial::write_str("Process: failed to retain deferred address space\r\n");
                } else {
                    serial::write_str("Process: deferred address-space cleanup failed\r\n");
                }
                arch::x86_64::halt();
            }
            Err(_) => {
                if crate::scheduler::restore_deferred_address_space_reclaim(
                    cpu_index,
                    slot_index,
                    address_space,
                )
                .is_err()
                {
                    serial::write_str("Process: failed to retain deferred address space\r\n");
                } else {
                    serial::write_str("Process: global frame allocator is unavailable\r\n");
                }
                arch::x86_64::halt();
            }
        }
    }

    while let Some((process_id, mut address_space, status)) =
        crate::scheduler::take_exited_user_space(cpu_index)
    {
        match memory::with_global_allocator(|allocator| address_space.destroy(allocator)) {
            Ok(Ok(true)) => {
                if !crate::scheduler::finish_exited_user_space(cpu_index, process_id) {
                    serial::write_str("Process: exited task bookkeeping was lost\r\n");
                    arch::x86_64::halt();
                }
                if status == 0 {
                    let mut output = serial::writer();
                    output.write_str(
                        "Process: user task exited with status 0; address space reclaimed (pid=",
                    );
                    output.write_decimal(process_id);
                    output.write_str(")\r\n");
                } else {
                    let mut output = serial::writer();
                    output.write_str(
                        "Process: user task exited with nonzero status; address space reclaimed (pid=",
                    );
                    output.write_decimal(process_id);
                    output.write_str(")\r\n");
                }
            }
            Ok(Ok(false)) => {
                match crate::scheduler::restore_exited_user_space(
                    cpu_index,
                    process_id,
                    address_space,
                ) {
                    Ok(true) => serial::write_str(
                        "Process: address-space reclamation deferred until frames are available\r\n",
                    ),
                    Ok(false) => {}
                    Err(_) => {
                        serial::write_str("Process: failed to retain exited address space\r\n");
                        arch::x86_64::halt();
                    }
                }
                return;
            }
            Ok(Err(_)) => {
                if crate::scheduler::restore_exited_user_space(cpu_index, process_id, address_space)
                    .is_err()
                {
                    serial::write_str("Process: failed to retain exited address space\r\n");
                } else {
                    serial::write_str("Process: failed to reclaim user address space\r\n");
                }
                arch::x86_64::halt();
            }
            Err(_) => {
                if crate::scheduler::restore_exited_user_space(cpu_index, process_id, address_space)
                    .is_err()
                {
                    serial::write_str("Process: failed to retain exited address space\r\n");
                } else {
                    serial::write_str("Process: global frame allocator is unavailable\r\n");
                }
                arch::x86_64::halt();
            }
        }
    }
}
