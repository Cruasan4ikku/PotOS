use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::mem::{align_of, size_of};
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::syscall::user_heap_grow_page;
use os_abi::{USER_HEAP_MAX_PAGES, USER_HEAP_PAGE_SIZE};

const FREE_BLOCK_ALIGNMENT: usize = 16;
const MAX_HEAP_BYTES: usize = USER_HEAP_MAX_PAGES * USER_HEAP_PAGE_SIZE;

#[repr(C, align(16))]
struct FreeBlock {
    size: usize,
    next: *mut FreeBlock,
}

#[repr(C)]
struct AllocationHeader {
    start: *mut u8,
    size: usize,
}

struct HeapState {
    free_blocks: *mut FreeBlock,
}

pub(crate) struct UserHeapAllocator {
    locked: AtomicBool,
    state: UnsafeCell<HeapState>,
}

unsafe impl Sync for UserHeapAllocator {}

impl UserHeapAllocator {
    pub(crate) const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            state: UnsafeCell::new(HeapState {
                free_blocks: ptr::null_mut(),
            }),
        }
    }

    fn lock(&self) {
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
    }

    unsafe fn allocate_locked(&self, layout: Layout) -> *mut u8 {
        if layout.size() >= MAX_HEAP_BYTES {
            return ptr::null_mut();
        }
        let Some(required) = layout
            .size()
            .checked_add(size_of::<AllocationHeader>())
            .and_then(|size| size.checked_add(layout.align() - 1))
        else {
            return ptr::null_mut();
        };
        if required > MAX_HEAP_BYTES {
            return ptr::null_mut();
        }

        let state = unsafe { &mut *self.state.get() };
        loop {
            if let Some(pointer) = unsafe { allocate_from_free_list(state, layout) } {
                return pointer;
            }
            let Ok(page) = user_heap_grow_page() else {
                return ptr::null_mut();
            };
            unsafe {
                insert_free_block(state, page as usize, USER_HEAP_PAGE_SIZE);
            }
        }
    }

    unsafe fn deallocate_locked(&self, pointer: *mut u8) {
        let header = unsafe {
            pointer
                .sub(size_of::<AllocationHeader>())
                .cast::<AllocationHeader>()
        };
        let allocation = unsafe { header.read() };
        let state = unsafe { &mut *self.state.get() };
        unsafe {
            insert_free_block(state, allocation.start as usize, allocation.size);
        }
    }
}

unsafe impl GlobalAlloc for UserHeapAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() == 0 {
            return layout.align() as *mut u8;
        }
        self.lock();
        let pointer = unsafe { self.allocate_locked(layout) };
        self.locked.store(false, Ordering::Release);
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, _layout: Layout) {
        if pointer.is_null() {
            return;
        }
        self.lock();
        unsafe {
            self.deallocate_locked(pointer);
        }
        self.locked.store(false, Ordering::Release);
    }
}

unsafe fn allocate_from_free_list(state: &mut HeapState, layout: Layout) -> Option<*mut u8> {
    let mut previous = ptr::null_mut::<FreeBlock>();
    let mut current = state.free_blocks;
    while !current.is_null() {
        let block_start = current as usize;
        let block_size = unsafe { (*current).size };
        let block_end = block_start.checked_add(block_size)?;
        let user_address = align_up(
            block_start.checked_add(size_of::<AllocationHeader>())?,
            layout.align(),
        )?;
        let header_address = user_address.checked_sub(size_of::<AllocationHeader>())?;
        let used_end = user_address.checked_add(layout.size())?;
        let rounded_end = align_up(used_end, FREE_BLOCK_ALIGNMENT)?;
        if rounded_end <= block_end {
            let allocation_start = if header_address - block_start >= size_of::<FreeBlock>() {
                header_address
            } else {
                block_start
            };
            let suffix_size = block_end - rounded_end;
            let allocation_end = if suffix_size >= size_of::<FreeBlock>() {
                rounded_end
            } else {
                block_end
            };
            let next = unsafe { (*current).next };
            if previous.is_null() {
                state.free_blocks = next;
            } else {
                unsafe {
                    (*previous).next = next;
                }
            }

            let prefix_size = header_address - block_start;
            if prefix_size >= size_of::<FreeBlock>() {
                unsafe {
                    insert_free_block(state, block_start, prefix_size);
                }
            }
            if suffix_size >= size_of::<FreeBlock>() {
                unsafe {
                    insert_free_block(state, rounded_end, suffix_size);
                }
            }
            let header = header_address as *mut AllocationHeader;
            unsafe {
                header.write(AllocationHeader {
                    start: allocation_start as *mut u8,
                    size: allocation_end - allocation_start,
                });
            }
            return Some(user_address as *mut u8);
        }
        previous = current;
        current = unsafe { (*current).next };
    }
    None
}

unsafe fn insert_free_block(state: &mut HeapState, address: usize, size: usize) {
    let block = address as *mut FreeBlock;
    let mut previous = ptr::null_mut::<FreeBlock>();
    let mut next = state.free_blocks;
    while !next.is_null() && (next as usize) < address {
        previous = next;
        next = unsafe { (*next).next };
    }
    unsafe {
        block.write(FreeBlock { size, next });
    }
    if previous.is_null() {
        state.free_blocks = block;
    } else {
        unsafe {
            (*previous).next = block;
        }
    }

    let mut merged = block;
    if !previous.is_null()
        && (previous as usize).checked_add(unsafe { (*previous).size }) == Some(block as usize)
    {
        unsafe {
            (*previous).size += (*block).size;
            (*previous).next = (*block).next;
        }
        merged = previous;
    }
    let following = unsafe { (*merged).next };
    if !following.is_null()
        && (merged as usize).checked_add(unsafe { (*merged).size }) == Some(following as usize)
    {
        unsafe {
            (*merged).size += (*following).size;
            (*merged).next = (*following).next;
        }
    }
}

fn align_up(value: usize, alignment: usize) -> Option<usize> {
    value
        .checked_add(alignment.checked_sub(1)?)
        .map(|value| value & !(alignment - 1))
}

const _: () = assert!(size_of::<AllocationHeader>() == FREE_BLOCK_ALIGNMENT);
const _: () = assert!(align_of::<FreeBlock>() == FREE_BLOCK_ALIGNMENT);
