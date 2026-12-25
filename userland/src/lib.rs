#![no_std]

pub mod doom;
extern crate alloc;

pub mod c_file;
pub mod c_runtime;
pub mod c_stdio;
mod heap;
pub mod syscall;

#[global_allocator]
static USER_HEAP_ALLOCATOR: heap::UserHeapAllocator = heap::UserHeapAllocator::new();
