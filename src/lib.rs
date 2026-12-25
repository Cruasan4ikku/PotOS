#![no_std]

extern crate alloc;

#[cfg(test)]
extern crate std;

#[path = "firmware/acpi.rs"]
pub mod acpi;
#[path = "process/address_space.rs"]
pub mod address_space;
#[path = "devices/audio.rs"]
pub mod audio;
#[path = "ui/document.rs"]
pub mod document;
#[path = "process/elf.rs"]
pub mod elf;
#[path = "core/event_queue.rs"]
pub mod event_queue;
#[path = "storage/fat16.rs"]
pub mod fat16;
#[path = "ui/graphics/mod.rs"]
pub mod graphics;
#[path = "memory/heap.rs"]
pub mod heap;
#[path = "storage/initramfs.rs"]
pub mod initramfs;
#[path = "memory/memory.rs"]
pub mod memory;
#[path = "network/protocol.rs"]
pub mod network;
#[path = "memory/paging.rs"]
pub mod paging;
#[path = "devices/pci.rs"]
pub mod pci;
#[path = "security/tls.rs"]
pub mod tls;
#[path = "security/x509.rs"]
pub mod x509;
