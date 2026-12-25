mod commands;
mod diagnostics;
mod editor;
mod file_manager;
mod files;
mod input;
mod network;
mod processes;
mod reaper;
mod renderer;
mod settings;
mod state;
use commands::{ShellWords, resolve_path};
use file_manager::{complete_pending_operation, input_prompt};
use files::{
    list_directory, print_disk, read_text_file, report_filesystem_service_error, write_text_file,
};
use network::{
    configure_network, configure_network_dhcp, http_get, listen_udp_endpoint, print_network_status,
    resolve_dns_name, resolve_network_address, send_udp_datagram,
};
use processes::{
    print_user_processes, run_user_program, wait_for_user_process, write_signed_decimal,
};

use core::arch::asm;

use os_kernel::document::{Document, DocumentAction, Node, NumberFormat};
use os_kernel::fat16;
use os_kernel::graphics::{self, DocumentLayout};
use os_kernel::memory::{self, MemorySummary};

use crate::{arch, framebuffer::Console, keyboard, mouse, serial, verify_and_zero_frame};

use input::{finish_line, render_input_line};
pub(crate) use reaper::reap_exited_user_tasks;
use renderer::{
    allocate_frame, handle_key, handle_pending_mouse, render_page, render_page_region,
    render_page_regions, show_action, trigger_invalid_opcode,
};
use state::{HELP_NODES, InputError, Navigation, Page};

const COMMAND_CAPACITY: usize = 128;
const FILE_BUFFER_CAPACITY: usize = 4096;
const STATUS_REFRESH_TICKS: u64 = 100;
const INITIAL_RENDER_BAND_HEIGHT: usize = 64;

pub fn run(
    summary: MemorySummary,
    hhdm_offset: u64,
    display: &mut Option<Console<'_>>,
    mouse: &mut Option<mouse::Mouse>,
) -> ! {
    let mut input = [0; COMMAND_CAPACITY];
    let mut skip_next_lf = false;
    let mut current_directory = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
    let mut current_directory_length = 0;
    let mut navigation = Navigation::new();
    if let Some(canvas) = display.as_ref() {
        navigation.display_width = canvas.width();
        navigation.display_height = canvas.height();
        navigation.display_pitch = canvas.pitch();
        navigation.display_address = canvas.address();
        navigation.display_bits_per_pixel = canvas.bits_per_pixel();
        let center = (canvas.width() / 2, canvas.height() / 2);
        navigation.pointer_target = center;
        navigation.cursor.set_position(center.0, center.1);
    }
    navigation.last_cursor_tick = arch::x86_64::timer_ticks();
    initialize_status_metrics(&mut navigation, summary);
    let mut initial_render_y = 0;

    loop {
        serial::write_str(input_prompt(&navigation).unwrap_or("os> "));
        let command = match read_line(
            &mut input,
            &mut skip_next_lf,
            display,
            &mut navigation,
            summary,
            hhdm_offset,
            &mut initial_render_y,
            mouse,
        ) {
            Ok(command) => command,
            Err(InputError::TooLong) => {
                serial::write_str("error: command is too long\r\n");
                continue;
            }
            Err(InputError::InvalidEncoding) => {
                serial::write_str("error: command is not valid ASCII\r\n");
                continue;
            }
        };

        if complete_pending_operation(&mut navigation, command) {
            render_page(display, &mut navigation, summary, hhdm_offset);
            continue;
        }

        let current_directory_text =
            core::str::from_utf8(&current_directory[..current_directory_length]).unwrap_or("");
        if command == "clear" {
            serial::write_str("\x1b[2J\x1b[H");
            continue;
        }
        if command == "pwd" {
            serial::write_str("/");
            serial::write_str(current_directory_text);
            serial::write_str("\r\n");
            continue;
        }
        if command == "cd" || command.starts_with("cd ") {
            match ShellWords::parse(command) {
                Ok(words) if words.len() <= 2 => {
                    let destination = words.get(1).unwrap_or("/");
                    let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                    match resolve_path(current_directory_text, destination, &mut resolved) {
                        Ok(path) => match crate::fs_service::list_files(path, |_| {}) {
                            Ok(()) => {
                                current_directory[..path.len()].copy_from_slice(path.as_bytes());
                                current_directory_length = path.len();
                            }
                            Err(error) => report_filesystem_service_error(error),
                        },
                        Err(()) => {
                            serial::write_str("Usage: cd [PATH] (path too long or invalid)\r\n")
                        }
                    }
                }
                Ok(_) => serial::write_str("Usage: cd [PATH]\r\n"),
                Err(error) => report_shell_parse_error(error),
            }
            continue;
        }
        if command == "edit" || command.starts_with("edit ") {
            match ShellWords::parse(command) {
                Ok(words) if words.len() <= 2 => {
                    if let Some(input_path) = words.get(1) {
                        let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                        match resolve_path(current_directory_text, input_path, &mut resolved) {
                            Ok(path) if !path.is_empty() => {
                                editor::open_app(&mut navigation, Some(path));
                            }
                            _ => serial::write_str(
                                "Usage: edit [PATH] (path too long or invalid)\r\n",
                            ),
                        }
                    } else {
                        editor::open_app(&mut navigation, None);
                    }
                    render_page(display, &mut navigation, summary, hhdm_offset);
                }
                Ok(_) => serial::write_str("Usage: edit [PATH]\r\n"),
                Err(error) => report_shell_parse_error(error),
            }
            continue;
        }
        if command == "run" || command.starts_with("run ") {
            match ShellWords::parse(command) {
                Ok(words) if words.len() <= 16 => {
                    let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                    let path = words.get(1).unwrap_or("bin/hello-user.elf");
                    match resolve_path(current_directory_text, path, &mut resolved) {
                        Ok(path) if !path.is_empty() => {
                            let mut arguments = [""; 14];
                            for (index, argument) in arguments.iter_mut().enumerate() {
                                let Some(value) = words.get(index + 2) else {
                                    break;
                                };
                                *argument = value;
                            }
                            let argument_count = words.len().saturating_sub(2);
                            run_user_program(path, &arguments[..argument_count]);
                        }
                        _ => serial::write_str("Usage: run [PATH] [ARG ...]\r\n"),
                    }
                }
                Ok(_) => serial::write_str("Usage: run [PATH] [ARG ...]\r\n"),
                Err(error) => report_shell_parse_error(error),
            }
            continue;
        }

        match command {
            "" => {}
            "help" => {
                diagnostics::print_help();
                show_action(
                    display,
                    &mut navigation,
                    DocumentAction::Help,
                    summary,
                    hhdm_offset,
                );
            }
            "mem" => {
                diagnostics::print_memory(summary, hhdm_offset);
                show_action(
                    display,
                    &mut navigation,
                    DocumentAction::Memory,
                    summary,
                    hhdm_offset,
                );
            }
            "uptime" => diagnostics::print_uptime(),
            "disk" => print_disk(),
            "net" => print_network_status(),
            "net config" => serial::write_str("Usage: net config IP/PREFIX GATEWAY\r\n"),
            "net resolve" => serial::write_str("Usage: net resolve IPv4\r\n"),
            "net dns" => serial::write_str("Usage: net dns NAME\r\n"),
            "net http" => serial::write_str("Usage: net http IPv4 [PATH]\r\n"),
            "net udp listen" => serial::write_str("Usage: net udp listen PORT\r\n"),
            "net udp send" => {
                serial::write_str("Usage: net udp send SOURCE_PORT IPv4 DEST_PORT PAYLOAD\r\n")
            }
            "net dhcp" => configure_network_dhcp(),
            _ if command.starts_with("net config ") => {
                configure_network(&command["net config ".len()..]);
            }
            _ if command.starts_with("net udp listen ") => {
                listen_udp_endpoint(&command["net udp listen ".len()..]);
            }
            _ if command.starts_with("net udp send ") => {
                send_udp_datagram(&command["net udp send ".len()..]);
            }
            _ if command.starts_with("net resolve ") => {
                resolve_network_address(&command["net resolve ".len()..]);
            }
            _ if command.starts_with("net dns ") => {
                resolve_dns_name(&command["net dns ".len()..]);
            }
            _ if command.starts_with("net http ") => {
                http_get(&command["net http ".len()..]);
            }
            "net udp" => serial::write_str(
                "Usage: net udp listen PORT | net udp send SOURCE_PORT IPv4 DEST_PORT PAYLOAD\r\n",
            ),
            _ if command.starts_with("net ") => {
                serial::write_str(
                    "Usage: net | net dhcp | net config IP/PREFIX GATEWAY | net resolve IPv4 | net dns NAME | net http IPv4 [PATH] | net udp listen PORT | net udp send SOURCE_PORT IPv4 DEST_PORT PAYLOAD\r\n",
                );
            }
            "format" => serial::write_str("Usage: format yes (erases the entire disk)\r\n"),
            "format yes" => match crate::fs_service::format() {
                Ok(()) => serial::write_str("Filesystem: FAT16 formatted and mounted\r\n"),
                Err(error) => report_filesystem_service_error(error),
            },
            "ls" => list_directory(current_directory_text),
            _ if command.starts_with("ls ") => {
                let input_path = &command["ls ".len()..];
                let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                if input_path.is_empty() || input_path.contains(' ') {
                    serial::write_str("Usage: ls [PATH]\r\n");
                } else {
                    match resolve_path(current_directory_text, input_path, &mut resolved) {
                        Ok(path) => list_directory(path),
                        Err(()) => {
                            serial::write_str("Usage: ls [PATH] (path too long or invalid)\r\n")
                        }
                    }
                }
            }
            "touch" => serial::write_str("Usage: touch PATH\r\n"),
            _ if command.starts_with("touch ") => {
                let input_path = &command["touch ".len()..];
                let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                match resolve_path(current_directory_text, input_path, &mut resolved) {
                    Ok(path) => match crate::fs_service::create_file(path) {
                        Ok(()) => serial::write_str("Filesystem: file created\r\n"),
                        Err(error) => report_filesystem_service_error(error),
                    },
                    Err(()) => serial::write_str("Usage: touch PATH\r\n"),
                }
            }
            "rm" => serial::write_str("Usage: rm PATH\r\n"),
            _ if command.starts_with("rm ") => {
                let input_path = &command["rm ".len()..];
                let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                match resolve_path(current_directory_text, input_path, &mut resolved) {
                    Ok(path) => match crate::fs_service::delete_file(path) {
                        Ok(()) => serial::write_str("Filesystem: file deleted\r\n"),
                        Err(error) => report_filesystem_service_error(error),
                    },
                    Err(()) => serial::write_str("Usage: rm PATH\r\n"),
                }
            }
            "mv" => serial::write_str("Usage: mv SOURCE DESTINATION\r\n"),
            _ if command.starts_with("mv ") => match ShellWords::parse(command) {
                Ok(words) if words.len() == 3 => {
                    let mut source_buffer = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                    let mut destination_buffer = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                    let source = words.get(1).unwrap_or("");
                    let destination = words.get(2).unwrap_or("");
                    match (
                        resolve_path(current_directory_text, source, &mut source_buffer),
                        resolve_path(current_directory_text, destination, &mut destination_buffer),
                    ) {
                        (Ok(source), Ok(destination)) => {
                            match crate::fs_service::rename_file(source, destination) {
                                Ok(()) => serial::write_str("Filesystem: file renamed\r\n"),
                                Err(error) => report_filesystem_service_error(error),
                            }
                        }
                        _ => serial::write_str("Usage: mv SOURCE DESTINATION\r\n"),
                    }
                }
                _ => serial::write_str("Usage: mv SOURCE DESTINATION\r\n"),
            },
            _ if command.starts_with("mkdir ") => {
                let input_path = &command["mkdir ".len()..];
                let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                if input_path.is_empty() || input_path.contains(' ') {
                    serial::write_str("Usage: mkdir PATH\r\n");
                } else {
                    match resolve_path(current_directory_text, input_path, &mut resolved) {
                        Ok(path) => match crate::fs_service::create_directory(path) {
                            Ok(()) => serial::write_str("Filesystem: directory created\r\n"),
                            Err(error) => report_filesystem_service_error(error),
                        },
                        Err(()) => {
                            serial::write_str("Usage: mkdir PATH (path too long or invalid)\r\n")
                        }
                    }
                }
            }
            _ if command.starts_with("cat ") => {
                let input_path = &command["cat ".len()..];
                let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                if input_path.is_empty() || input_path.contains(' ') {
                    serial::write_str("Usage: cat NAME\r\n");
                } else {
                    match resolve_path(current_directory_text, input_path, &mut resolved) {
                        Ok(path) => read_text_file(path),
                        Err(()) => {
                            serial::write_str("Usage: cat PATH (path too long or invalid)\r\n")
                        }
                    }
                }
            }
            _ if command.starts_with("write ") => {
                let arguments = &command["write ".len()..];
                match arguments.split_once(' ') {
                    Some((name, contents)) if !name.is_empty() => {
                        let mut resolved = [0; os_kernel::fat16::MAX_PATH_LENGTH + 1];
                        match resolve_path(current_directory_text, name, &mut resolved) {
                            Ok(path) => write_text_file(path, contents.as_bytes()),
                            Err(()) => serial::write_str(
                                "Usage: write PATH CONTENT (path too long or invalid)\r\n",
                            ),
                        }
                    }
                    _ => serial::write_str("Usage: write NAME CONTENT\r\n"),
                }
            }
            "tasks" => diagnostics::print_tasks(),
            "ps" => print_user_processes(),
            "alloc" => allocate_frame(hhdm_offset, display, &mut navigation, summary),
            "wait" => serial::write_str("Usage: wait <pid>\r\n"),
            _ if command.starts_with("wait ") => {
                let process_id = &command["wait ".len()..];
                match process_id.parse::<u64>() {
                    Ok(process_id) if process_id != 0 => match wait_for_user_process(process_id) {
                        Ok(status) => {
                            let mut output = serial::writer();
                            output.write_str("Process: pid=");
                            output.write_decimal(process_id);
                            output.write_str(" exited with status ");
                            write_signed_decimal(&mut output, status);
                            output.write_str("\r\n");
                        }
                        Err(()) => serial::write_str("Process: pid not found\r\n"),
                    },
                    _ => serial::write_str("Usage: wait <pid>\r\n"),
                }
            }
            "open home" => show_action(
                display,
                &mut navigation,
                DocumentAction::Home,
                summary,
                hhdm_offset,
            ),
            "open memory" => show_action(
                display,
                &mut navigation,
                DocumentAction::Memory,
                summary,
                hhdm_offset,
            ),
            "files" | "open files" => show_action(
                display,
                &mut navigation,
                DocumentAction::Files,
                summary,
                hhdm_offset,
            ),
            "fault" => trigger_invalid_opcode(),
            "shutdown" => crate::power::shutdown(),
            "reboot" => crate::power::reboot(),
            "halt" => {
                serial::write_str("Halting CPU\r\n");
                arch::x86_64::halt();
            }
            _ => serial::write_str("error: unknown command; try `help`\r\n"),
        }
    }
}

fn report_shell_parse_error(error: commands::ParseError) {
    match error {
        commands::ParseError::TooManyArguments => {
            serial::write_str("Shell: too many arguments\r\n")
        }
        commands::ParseError::UnclosedQuote => serial::write_str("Shell: unmatched quote\r\n"),
        commands::ParseError::TrailingEscape => {
            serial::write_str("Shell: trailing escape character\r\n")
        }
    }
}

fn initialize_status_metrics(navigation: &mut Navigation, summary: MemorySummary) {
    navigation.last_status_tick = arch::x86_64::timer_ticks();
    let (cpu_ticks, idle_ticks) = cpu_tick_totals();
    navigation.cpu_tick_baseline = cpu_ticks;
    navigation.idle_tick_baseline = idle_ticks;
    update_memory_metric(navigation, summary);
}

fn update_status_metrics(navigation: &mut Navigation, summary: MemorySummary) {
    let (cpu_ticks, idle_ticks) = cpu_tick_totals();
    let elapsed_ticks = cpu_ticks.saturating_sub(navigation.cpu_tick_baseline);
    let idle_elapsed_ticks = idle_ticks.saturating_sub(navigation.idle_tick_baseline);
    if elapsed_ticks == 0 {
        navigation.cpu_usage_percent = None;
    } else {
        let busy_ticks = elapsed_ticks.saturating_sub(idle_elapsed_ticks);
        navigation.cpu_usage_percent =
            Some(((u128::from(busy_ticks) * 100 / u128::from(elapsed_ticks)).min(100)) as u8);
    }
    navigation.cpu_tick_baseline = cpu_ticks;
    navigation.idle_tick_baseline = idle_ticks;
    update_memory_metric(navigation, summary);
}

fn cpu_tick_totals() -> (u64, u64) {
    let cpu_count = crate::smp::scheduler_cpu_count();
    let cpu_ticks = crate::scheduler::cpu_ticks();
    let idle_ticks = crate::scheduler::cpu_idle_ticks();
    cpu_ticks
        .iter()
        .zip(idle_ticks.iter())
        .take(cpu_count)
        .fold((0, 0), |(total, idle), (cpu_total, cpu_idle)| {
            (
                total.saturating_add(*cpu_total),
                idle.saturating_add(*cpu_idle),
            )
        })
}

fn update_memory_metric(navigation: &mut Navigation, summary: MemorySummary) {
    match memory::available_bytes() {
        Ok(available_bytes) if available_bytes <= summary.allocatable_bytes => {
            navigation.used_memory_bytes = Some(summary.allocatable_bytes - available_bytes);
            navigation.memory_metrics_error_reported = false;
        }
        Ok(_) | Err(_) => {
            navigation.used_memory_bytes = None;
            if !navigation.memory_metrics_error_reported {
                serial::write_str("GUI: RAM metrics are unavailable\r\n");
                navigation.memory_metrics_error_reported = true;
            }
        }
    }
}

fn read_line<'a>(
    buffer: &'a mut [u8; COMMAND_CAPACITY],
    skip_next_lf: &mut bool,
    display: &mut Option<Console<'_>>,
    navigation: &mut Navigation,
    summary: MemorySummary,
    hhdm_offset: u64,
    initial_render_y: &mut usize,
    mouse: &mut Option<mouse::Mouse>,
) -> Result<&'a str, InputError> {
    let mut length = 0;
    let mut too_long = false;
    let mut control_down = false;
    let mut alt_down = false;
    let mut shift_down = false;
    navigation.clear_console_input();

    loop {
        if let Some(canvas) = display.as_ref() {
            let height = canvas.height();
            if *initial_render_y < height {
                let band_height = INITIAL_RENDER_BAND_HEIGHT.min(height - *initial_render_y);
                let dirty = graphics::Rect::new(0, *initial_render_y, canvas.width(), band_height);
                render_page_region(display, navigation, summary, hhdm_offset, Some(dirty));
                *initial_render_y += band_height;
            }
        } else {
            *initial_render_y = usize::MAX;
        }

        if let Some(byte) = serial::try_read_byte() {
            if *skip_next_lf {
                *skip_next_lf = false;
                if byte == b'\n' {
                    continue;
                }
            }

            match byte {
                b'\r' => {
                    *skip_next_lf = true;
                    serial::write_str("\r\n");
                    navigation.clear_console_input();
                    render_input_line(
                        display,
                        &[],
                        &mut navigation.cursor,
                        navigation.console_open,
                    );
                    return finish_line(&buffer[..length], too_long);
                }
                b'\n' => {
                    serial::write_str("\r\n");
                    navigation.clear_console_input();
                    render_input_line(
                        display,
                        &[],
                        &mut navigation.cursor,
                        navigation.console_open,
                    );
                    return finish_line(&buffer[..length], too_long);
                }
                0x08 | 0x7F => {
                    if too_long {
                        too_long = false;
                    } else if length > 0 {
                        length -= 1;
                        serial::write_str("\x08 \x08");
                    }
                    if navigation.console_open {
                        navigation.set_console_input(&buffer[..length]);
                        render_input_line(display, &buffer[..length], &mut navigation.cursor, true);
                    }
                }
                0x20..=0x7E => {
                    if length < buffer.len() && !too_long {
                        buffer[length] = byte;
                        length += 1;
                        serial::write_byte(byte);
                        if navigation.console_open {
                            navigation.set_console_input(&buffer[..length]);
                            render_input_line(
                                display,
                                &buffer[..length],
                                &mut navigation.cursor,
                                true,
                            );
                        }
                    } else {
                        too_long = true;
                    }
                }
                _ => {}
            }
            continue;
        }

        if navigation.pending_file_operation.is_none() {
            if let Some(mouse) = mouse.as_mut() {
                handle_pending_mouse(
                    mouse,
                    display,
                    navigation,
                    summary,
                    hhdm_offset,
                    &buffer[..length],
                );
            }
        }
        let timer_tick = arch::x86_64::timer_ticks();
        if timer_tick.saturating_sub(navigation.last_status_tick) >= STATUS_REFRESH_TICKS {
            navigation.last_status_tick = timer_tick;
            update_status_metrics(navigation, summary);
            if let Some(canvas) = display.as_ref() {
                let dirty = graphics::taskbar_status_damage(canvas.width(), canvas.height());
                render_page_region(display, navigation, summary, hhdm_offset, Some(dirty));
            }
        }
        if timer_tick != navigation.last_cursor_tick {
            navigation.last_cursor_tick = timer_tick;
            if let Some(canvas) = display.as_mut() {
                let old_position = navigation.cursor.position();
                let old_bounds = navigation.cursor.bounds();
                navigation.cursor.move_to(
                    canvas,
                    navigation.pointer_target.0,
                    navigation.pointer_target.1,
                );
                let new_position = navigation.cursor.position();
                let new_bounds = navigation.cursor.bounds();
                if old_position != new_position {
                    if let Some(bounds) = old_bounds {
                        canvas.present_rect(bounds);
                    }
                    if let Some(bounds) = new_bounds {
                        canvas.present_rect(bounds);
                        canvas.draw_pointer_overlay(new_position.0, new_position.1);
                    }
                }
            }
            if navigation.pointer_focus_pending {
                navigation.pointer_focus_pending = false;
                if navigation.focused_link != navigation.pointer_focus_target {
                    let previous_bounds = navigation
                        .focused_link
                        .and_then(|index| navigation.links.focus_bounds(index));
                    let current_bounds = navigation
                        .pointer_focus_target
                        .and_then(|index| navigation.links.focus_bounds(index));
                    let dirty_regions = match (previous_bounds, current_bounds) {
                        (Some(previous), Some(current)) if previous == current => {
                            [Some(previous), None]
                        }
                        (Some(previous), Some(current)) => [Some(previous), Some(current)],
                        (Some(previous), None) => [Some(previous), None],
                        (None, Some(current)) => [Some(current), None],
                        (None, None) => [None, None],
                    };
                    navigation.focused_link = navigation.pointer_focus_target;
                    render_page_regions(display, navigation, summary, hhdm_offset, &dirty_regions);
                    if dirty_regions.iter().any(Option::is_some) {
                        render_input_line(
                            display,
                            &buffer[..length],
                            &mut navigation.cursor,
                            navigation.console_open,
                        );
                    }
                }
            }
        }
        if let Some(event) = keyboard::poll_event() {
            if crate::input_service::route_keyboard_event(event) {
                continue;
            }
            match event.key {
                keyboard::Key::Control => control_down = event.pressed,
                keyboard::Key::Alt => alt_down = event.pressed,
                keyboard::Key::Shift => shift_down = event.pressed,
                _ => {}
            }
            if !event.pressed {
                continue;
            }
            let key = event.key;
            if key == keyboard::Key::Character(b't') && control_down && alt_down {
                navigation.console_open = !navigation.console_open;
                length = 0;
                too_long = false;
                navigation.clear_console_input();
                render_page(display, navigation, summary, hhdm_offset);
                continue;
            }
            if !navigation.console_open
                && matches!(navigation.page, Page::Editor)
                && navigation.active_task == Some(DocumentAction::Editor)
                && editor::handle_key(navigation, key, shift_down, control_down)
            {
                render_page(display, navigation, summary, hhdm_offset);
                continue;
            }
            match key {
                keyboard::Key::Tab | keyboard::Key::ArrowDown | keyboard::Key::ArrowUp
                    if length == 0 && navigation.pending_file_operation.is_none() =>
                {
                    handle_key(key, display, navigation, summary, hhdm_offset);
                    continue;
                }
                keyboard::Key::Enter
                    if length == 0 && navigation.pending_file_operation.is_none() =>
                {
                    handle_key(key, display, navigation, summary, hhdm_offset);
                    continue;
                }
                keyboard::Key::Backspace => {
                    if !navigation.console_open {
                        continue;
                    }
                    if too_long {
                        too_long = false;
                    } else if length > 0 {
                        length -= 1;
                    }
                    navigation.set_console_input(&buffer[..length]);
                    render_input_line(display, &buffer[..length], &mut navigation.cursor, true);
                    continue;
                }
                keyboard::Key::Character(byte) => {
                    if !navigation.console_open {
                        continue;
                    }
                    if length < buffer.len() && !too_long {
                        buffer[length] = byte;
                        length += 1;
                        navigation.set_console_input(&buffer[..length]);
                        render_input_line(display, &buffer[..length], &mut navigation.cursor, true);
                    } else {
                        too_long = true;
                    }
                    continue;
                }
                keyboard::Key::Enter => {
                    serial::write_str("\r\n");
                    navigation.clear_console_input();
                    render_input_line(
                        display,
                        &[],
                        &mut navigation.cursor,
                        navigation.console_open,
                    );
                    return finish_line(&buffer[..length], too_long);
                }
                keyboard::Key::Tab
                | keyboard::Key::ArrowDown
                | keyboard::Key::ArrowUp
                | keyboard::Key::ArrowLeft
                | keyboard::Key::ArrowRight
                | keyboard::Key::Escape
                | keyboard::Key::Control
                | keyboard::Key::Shift
                | keyboard::Key::Alt => continue,
            }
        }
        diagnostics::report_dropped_input();
        arch::x86_64::wait_for_interrupt();
    }
}
