#[path = "syscalls/drawing.rs"]
mod drawing;
#[path = "syscalls/info.rs"]
mod info;
#[path = "syscalls/surfaces.rs"]
mod surfaces;

pub(crate) use drawing::{syscall_draw_text, syscall_fill_rect};
pub(crate) use info::syscall_info;
pub(crate) use surfaces::{
    close_process, syscall_close_surface, syscall_create_surface, syscall_present_surface,
    syscall_upload_indexed_surface, syscall_upload_surface,
};
