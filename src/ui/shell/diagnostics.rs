use super::*;

pub(super) fn print_help() {
    serial::write_str(
        "Commands:\r\n  help        show this help\r\n  clear       clear the terminal view\r\n  pwd         show the current directory\r\n  cd [PATH]   change directory (default: root)\r\n  mem         show memory map summary\r\n  disk        show VirtIO block capacity\r\n  net         show IPv4 and ARP status\r\n  net dhcp    configure IPv4 using DHCP\r\n  net config IP/PREFIX GATEWAY  set static IPv4\r\n  net resolve IPv4  resolve a neighbor with ARP\r\n  net udp listen PORT  receive one UDP datagram\r\n  format yes  erase and format the disk as FAT16\r\n  ls [PATH]   list a directory (default: current)\r\n  mkdir PATH  create a directory\r\n  cat PATH    print a file\r\n  write PATH CONTENT  create or replace a text file\r\n  edit [PATH] open a GUI text editor\r\n  uptime      show elapsed seconds\r\n  tasks       show kernel task counters\r\n  ps          list user processes\r\n  run [PATH] [ARG ...]  launch an initramfs program\r\n  wait <pid>  wait and report its exit status\r\n  alloc       allocate and test a frame\r\n  open home   show the home document\r\n  open memory show the memory document\r\n  shutdown    power off the machine\r\n  reboot      restart the machine\r\n  fault       trigger a test invalid-opcode exception\r\n  halt        stop the CPU\r\nCtrl+Alt+T toggles the GUI command console.\r\nArguments support single/double quotes and backslash escaping.\r\nType commands in the QEMU window or over serial.\r\n",
    );
}

pub(super) fn print_memory(summary: MemorySummary, hhdm_offset: u64) {
    serial::write_str("Usable memory: ");
    serial::write_decimal(summary.allocatable_bytes / (1024 * 1024));
    serial::write_str(" MiB in ");
    serial::write_decimal(summary.usable_regions as u64);
    serial::write_str(" regions\r\nHHDM offset: ");
    serial::write_hex(hhdm_offset);
    serial::write_str("\r\n");
}

pub(super) fn print_uptime() {
    let ticks = arch::x86_64::timer_ticks();
    serial::write_str("Uptime: ");
    serial::write_decimal(ticks / 100);
    serial::write_byte(b'.');
    serial::write_decimal(ticks % 100 / 10);
    serial::write_str(" seconds\r\n");
}

pub(super) fn print_tasks() {
    let ticks = crate::scheduler::worker_ticks();
    serial::write_str("Tasks: worker-1=");
    serial::write_decimal(ticks[0]);
    serial::write_str(" worker-2=");
    serial::write_decimal(ticks[1]);
    serial::write_str(" CPU ticks:");
    let cpu_ticks = crate::scheduler::cpu_ticks();
    for (cpu, ticks) in cpu_ticks
        .iter()
        .take(crate::smp::scheduler_cpu_count())
        .enumerate()
    {
        serial::write_byte(b' ');
        serial::write_decimal(cpu as u64);
        serial::write_byte(b'=');
        serial::write_decimal(*ticks);
    }
    serial::write_str(" CPU tasks:");
    let cpu_worker_ticks = crate::scheduler::cpu_worker_ticks();
    for (cpu, ticks) in cpu_worker_ticks
        .iter()
        .take(crate::smp::scheduler_cpu_count())
        .enumerate()
    {
        serial::write_byte(b' ');
        serial::write_decimal(cpu as u64);
        serial::write_byte(b'=');
        serial::write_decimal(ticks[0]);
        serial::write_byte(b'/');
        serial::write_decimal(ticks[1]);
    }
    serial::write_str(" TSS stack updates:");
    for (cpu, updates) in (0..crate::smp::scheduler_cpu_count())
        .map(|cpu| (cpu, arch::x86_64::kernel_entry_stack_updates(cpu)))
    {
        serial::write_byte(b' ');
        serial::write_decimal(cpu as u64);
        serial::write_byte(b'=');
        serial::write_decimal(updates);
    }
    let (heap_stress_cpus, heap_stress_failures) = crate::scheduler::heap_stress_results();
    serial::write_str(" Heap stress: CPUs=");
    serial::write_decimal(heap_stress_cpus);
    serial::write_str(" failures=");
    serial::write_decimal(heap_stress_failures);
    serial::write_str("\r\n");
}

pub(super) fn report_dropped_input() {
    let dropped = keyboard::take_dropped_events()
        .saturating_add(mouse::take_dropped_events())
        .saturating_add(serial::take_dropped_bytes());
    if dropped != 0 {
        serial::write_str("Input: dropped ");
        serial::write_decimal(dropped);
        serial::write_str(" events/bytes because an input queue was full\r\n");
    }
    let errors = serial::take_input_errors();
    if errors != 0 {
        serial::write_str("Serial: received ");
        serial::write_decimal(errors);
        serial::write_str(" UART input errors\r\n");
    }
}
