use core::ptr;
use core::sync::atomic::{Ordering, fence};

use os_kernel::memory::{MemoryMapError, PAGE_SIZE};
use os_kernel::paging;
use os_kernel::pci;

#[path = "virtio_net/platform.rs"]
mod platform;
#[path = "virtio_net/queue.rs"]
mod queue;
use queue::{VirtQueue, VirtioNetHeader, VirtqDescriptor};

const RX_QUEUE_INDEX: u16 = 0;
const TX_QUEUE_INDEX: u16 = 1;
const QUEUE_SIZE: usize = 8;
const RX_BUFFER_COUNT: usize = QUEUE_SIZE;
const DMA_FRAME_COUNT: usize = 2 * 3 + RX_BUFFER_COUNT + 1;
#[allow(dead_code)]
const NET_HEADER_SIZE: usize = 12;
#[allow(dead_code)]
const MAX_FRAME_SIZE: usize = 1514;
const NETWORK_TIMEOUT_SPINS: usize = 10_000_000;
#[cfg(feature = "qemu-virtio-net-test")]
const TEST_LOCAL_IP: [u8; 4] = [192, 0, 2, 1];
#[cfg(feature = "qemu-virtio-net-test")]
const TEST_PEER_IP: [u8; 4] = [192, 0, 2, 2];
const VIRTIO_STATUS_ACKNOWLEDGE: u8 = 1;
const VIRTIO_STATUS_DRIVER: u8 = 2;
const VIRTIO_STATUS_DRIVER_OK: u8 = 4;
const VIRTIO_STATUS_FEATURES_OK: u8 = 8;
const VIRTIO_NET_FEATURE_MAC: u32 = 1 << 5;
const VIRTIO_FEATURE_VERSION_1: u32 = 1;
const VIRTQ_DESC_F_WRITE: u16 = 2;
const DEVICE_STATUS_OFFSET: usize = 20;
const DEVICE_FEATURE_SELECT_OFFSET: usize = 0;
const DEVICE_FEATURE_OFFSET: usize = 4;
const DRIVER_FEATURE_SELECT_OFFSET: usize = 8;
const DRIVER_FEATURE_OFFSET: usize = 12;
const QUEUE_SELECT_OFFSET: usize = 22;
const QUEUE_SIZE_OFFSET: usize = 24;
const QUEUE_ENABLE_OFFSET: usize = 28;
const QUEUE_NOTIFY_OFFSET: usize = 30;
const QUEUE_DESC_OFFSET: usize = 32;
const QUEUE_DRIVER_OFFSET: usize = 40;
const QUEUE_DEVICE_OFFSET: usize = 48;
const DEVICE_CONFIG_GENERATION_OFFSET: usize = 21;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)]
pub enum Error {
    Pci(pci::Error),
    Paging(paging::Error),
    Memory(MemoryMapError),
    AllocatorUnavailable,
    OutOfMemory,
    MultipleDevices,
    InvalidBar,
    InvalidMmioRegion,
    MmioMapRollbackFailed,
    DmaRollbackFailed,
    DmaAddressInvalid,
    DeviceResetTimeout,
    FeatureNotSupported,
    FeatureNegotiationFailed,
    InvalidQueue,
    QueueEnableFailed,
    QueueTimeout,
    QueueCompletionInvalid,
    InvalidMacAddress,
    InvalidFrame,
    FrameTooLarge,
    #[cfg(feature = "qemu-virtio-net-test")]
    NetworkEchoTimeout,
    #[cfg(feature = "qemu-virtio-net-test")]
    NetworkArpTimeout,
    #[cfg(feature = "qemu-virtio-net-test")]
    NetworkPacketInvalid,
}

#[derive(Clone, Copy)]
struct MmioRegion {
    base: usize,
    length: usize,
}

impl MmioRegion {
    fn pointer(&self, offset: usize, length: usize) -> Result<*mut u8, Error> {
        let end = offset.checked_add(length).ok_or(Error::InvalidMmioRegion)?;
        if end > self.length {
            return Err(Error::InvalidMmioRegion);
        }
        self.base
            .checked_add(offset)
            .map(|address| address as *mut u8)
            .ok_or(Error::InvalidMmioRegion)
    }

    fn read_u8(&self, offset: usize) -> Result<u8, Error> {
        Ok(unsafe { ptr::read_volatile(self.pointer(offset, size_of::<u8>())?) })
    }

    fn read_u16(&self, offset: usize) -> Result<u16, Error> {
        let pointer = self.pointer(offset, size_of::<u16>())?;
        if pointer as usize & (core::mem::align_of::<u16>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        Ok(unsafe { ptr::read_volatile(pointer.cast::<u16>()) })
    }

    fn read_u32(&self, offset: usize) -> Result<u32, Error> {
        let pointer = self.pointer(offset, size_of::<u32>())?;
        if pointer as usize & (core::mem::align_of::<u32>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        Ok(unsafe { ptr::read_volatile(pointer.cast::<u32>()) })
    }

    fn write_u8(&self, offset: usize, value: u8) -> Result<(), Error> {
        unsafe {
            ptr::write_volatile(self.pointer(offset, size_of::<u8>())?, value);
        }
        Ok(())
    }

    fn write_u16(&self, offset: usize, value: u16) -> Result<(), Error> {
        let pointer = self.pointer(offset, size_of::<u16>())?;
        if pointer as usize & (core::mem::align_of::<u16>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        unsafe {
            ptr::write_volatile(pointer.cast::<u16>(), value);
        }
        Ok(())
    }

    fn write_u32(&self, offset: usize, value: u32) -> Result<(), Error> {
        let pointer = self.pointer(offset, size_of::<u32>())?;
        if pointer as usize & (core::mem::align_of::<u32>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        unsafe {
            ptr::write_volatile(pointer.cast::<u32>(), value);
        }
        Ok(())
    }

    fn write_u64(&self, offset: usize, value: u64) -> Result<(), Error> {
        let pointer = self.pointer(offset, size_of::<u64>())?;
        if pointer as usize & (core::mem::align_of::<u64>() - 1) != 0 {
            return Err(Error::InvalidMmioRegion);
        }
        unsafe {
            ptr::write_volatile(pointer.cast::<u64>(), value);
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct DmaFrame {
    physical: u64,
    virtual_address: u64,
}

impl DmaFrame {
    const EMPTY: Self = Self {
        physical: 0,
        virtual_address: 0,
    };
}

pub struct VirtioNet {
    common: MmioRegion,
    notify: MmioRegion,
    device_config: MmioRegion,
    notify_multiplier: u32,
    rx_queue: VirtQueue,
    tx_queue: VirtQueue,
    rx_buffers: [DmaFrame; RX_BUFFER_COUNT],
    tx_buffer: DmaFrame,
    mac: [u8; 6],
}

impl VirtioNet {
    pub fn mac_address(&self) -> [u8; 6] {
        self.mac
    }

    #[allow(dead_code)]
    pub fn send_frame(&mut self, frame: &[u8]) -> Result<(), Error> {
        if frame.len() < 14 {
            return Err(Error::InvalidFrame);
        }
        if frame.len() > MAX_FRAME_SIZE || frame.len() + NET_HEADER_SIZE > PAGE_SIZE as usize {
            return Err(Error::FrameTooLarge);
        }

        let buffer = self.tx_buffer.virtual_address as *mut u8;
        unsafe {
            ptr::write_volatile(buffer.cast::<VirtioNetHeader>(), VirtioNetHeader::EMPTY);
            ptr::copy_nonoverlapping(frame.as_ptr(), buffer.add(NET_HEADER_SIZE), frame.len());
        }
        let descriptor = self.tx_queue.frames[0].virtual_address as *mut VirtqDescriptor;
        unsafe {
            ptr::write_volatile(
                descriptor,
                VirtqDescriptor {
                    address: self.tx_buffer.physical,
                    length: (NET_HEADER_SIZE + frame.len()) as u32,
                    flags: 0,
                    next: 0,
                },
            );
        }
        self.tx_queue.add_available(0);
        self.tx_queue.notify(self.notify, self.notify_multiplier)?;

        let starting_index = self.tx_queue.used_index;
        let mut completed_index = starting_index;
        for _ in 0..NETWORK_TIMEOUT_SPINS {
            let observed = unsafe { ptr::read_volatile(self.tx_queue.used_index_pointer()) };
            if observed != starting_index {
                completed_index = observed;
                break;
            }
            core::hint::spin_loop();
        }
        if completed_index == starting_index {
            return Err(Error::QueueTimeout);
        }
        if completed_index != starting_index.wrapping_add(1) {
            return Err(Error::QueueCompletionInvalid);
        }
        fence(Ordering::Acquire);
        let used_element = self.tx_queue.read_used_element(starting_index);
        if used_element.id != 0 {
            return Err(Error::QueueCompletionInvalid);
        }
        self.tx_queue.used_index = completed_index;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn receive_frame(&mut self, output: &mut [u8]) -> Result<Option<usize>, Error> {
        let current_index = self.rx_queue.used_index;
        let observed_index = unsafe { ptr::read_volatile(self.rx_queue.used_index_pointer()) };
        let pending = observed_index.wrapping_sub(current_index);
        if pending == 0 {
            return Ok(None);
        }
        if pending > self.rx_queue.size {
            return Err(Error::QueueCompletionInvalid);
        }

        fence(Ordering::Acquire);
        let used_element = self.rx_queue.read_used_element(current_index);
        let descriptor_index =
            usize::try_from(used_element.id).map_err(|_| Error::QueueCompletionInvalid)?;
        if descriptor_index >= RX_BUFFER_COUNT {
            return Err(Error::QueueCompletionInvalid);
        }
        self.rx_queue.used_index = current_index.wrapping_add(1);

        let buffer = self.rx_buffers[descriptor_index].virtual_address as *const u8;
        let packet_length =
            usize::try_from(used_element.length).map_err(|_| Error::QueueCompletionInvalid)?;
        let frame_length = packet_length.checked_sub(NET_HEADER_SIZE);
        let frame_length = match frame_length {
            Some(length) => length,
            None => {
                self.repost_rx_buffer(descriptor_index)?;
                return Err(Error::QueueCompletionInvalid);
            }
        };
        if packet_length > PAGE_SIZE as usize {
            self.repost_rx_buffer(descriptor_index)?;
            return Err(Error::QueueCompletionInvalid);
        }
        if frame_length > output.len() {
            self.repost_rx_buffer(descriptor_index)?;
            return Err(Error::FrameTooLarge);
        }
        if frame_length < 14 {
            self.repost_rx_buffer(descriptor_index)?;
            return Err(Error::InvalidFrame);
        }
        unsafe {
            ptr::copy_nonoverlapping(
                buffer.add(NET_HEADER_SIZE),
                output.as_mut_ptr(),
                frame_length,
            );
        }
        self.repost_rx_buffer(descriptor_index)?;
        Ok(Some(frame_length))
    }

    #[allow(dead_code)]
    fn repost_rx_buffer(&mut self, descriptor_index: usize) -> Result<(), Error> {
        let descriptor = self.rx_queue.frames[0].virtual_address as *mut VirtqDescriptor;
        unsafe {
            ptr::write_volatile(
                descriptor.add(descriptor_index),
                VirtqDescriptor {
                    address: self.rx_buffers[descriptor_index].physical,
                    length: PAGE_SIZE as u32,
                    flags: VIRTQ_DESC_F_WRITE,
                    next: 0,
                },
            );
        }
        self.rx_queue.add_available(descriptor_index as u16);
        self.rx_queue.notify(self.notify, self.notify_multiplier)
    }

    #[cfg(feature = "qemu-virtio-net-test")]
    pub fn self_test(&mut self) -> Result<(), Error> {
        let mut arp_request = [0; 60];
        let arp_request_length = os_kernel::network::build_arp_request_frame(
            &mut arp_request,
            self.mac,
            TEST_LOCAL_IP,
            TEST_PEER_IP,
        )
        .map_err(|_| Error::NetworkPacketInvalid)?;
        self.send_frame(&arp_request[..arp_request_length])?;
        crate::serial::write_str("VirtIO net: ARP request transmitted\r\n");

        let mut response = [0; MAX_FRAME_SIZE];
        let mut peer_mac = None;
        for _ in 0..NETWORK_TIMEOUT_SPINS {
            if let Some(response_length) = self.receive_frame(&mut response)? {
                let ethernet =
                    match os_kernel::network::parse_ethernet_frame(&response[..response_length]) {
                        Ok(frame) => frame,
                        Err(_) => continue,
                    };
                if ethernet.ether_type != 0x0806 {
                    continue;
                }
                let arp = os_kernel::network::parse_arp_packet(ethernet.payload)
                    .map_err(|_| Error::NetworkPacketInvalid)?;
                if arp.operation == os_kernel::network::ArpOperation::Reply
                    && arp.sender_ip == TEST_PEER_IP
                    && arp.target_ip == TEST_LOCAL_IP
                    && arp.target_mac == self.mac
                    && ethernet.destination == self.mac
                    && ethernet.source == arp.sender_mac
                {
                    peer_mac = Some(arp.sender_mac);
                    break;
                }
            } else {
                core::hint::spin_loop();
            }
        }
        let peer_mac = peer_mac.ok_or(Error::NetworkArpTimeout)?;
        crate::serial::write_str("VirtIO net: test peer resolved by ARP\r\n");

        let mut request = [0; 60];
        let request_length = build_echo_frame(self.mac, peer_mac, &mut request)?;
        self.send_frame(&request[..request_length])?;
        crate::serial::write_str("VirtIO net: test frame transmitted\r\n");

        let mut reported_receive = false;
        for _ in 0..NETWORK_TIMEOUT_SPINS {
            if let Some(response_length) = self.receive_frame(&mut response)? {
                if !reported_receive {
                    crate::serial::write_str("VirtIO net: received frame length=");
                    crate::serial::write_decimal(response_length as u64);
                    crate::serial::write_str("\r\n");
                    reported_receive = true;
                }
                if response_length == request_length
                    && response[..response_length] == request[..request_length]
                {
                    let ethernet = os_kernel::network::parse_ethernet_frame(&response)
                        .map_err(|_| Error::NetworkPacketInvalid)?;
                    if ethernet.ether_type != 0x0800 {
                        return Err(Error::NetworkPacketInvalid);
                    }
                    let ipv4 = os_kernel::network::parse_ipv4_packet(ethernet.payload)
                        .map_err(|_| Error::NetworkPacketInvalid)?;
                    let udp = os_kernel::network::parse_udp_datagram(&ipv4)
                        .map_err(|_| Error::NetworkPacketInvalid)?;
                    if ethernet.destination != peer_mac
                        || ethernet.source != self.mac
                        || ipv4.source != TEST_LOCAL_IP
                        || ipv4.destination != TEST_PEER_IP
                        || udp.source_port != 12345
                        || udp.destination_port != 54321
                        || udp.payload != b"OS-VIRTIO-UDP-v1"
                    {
                        return Err(Error::NetworkPacketInvalid);
                    }
                    crate::serial::write_str("VirtIO net: test frame echoed\r\n");
                    return Ok(());
                }
            } else {
                core::hint::spin_loop();
            }
        }
        Err(Error::NetworkEchoTimeout)
    }

    fn configure(&mut self, hhdm_offset: u64) -> Result<(), Error> {
        self.common.write_u8(DEVICE_STATUS_OFFSET, 0)?;
        for _ in 0..NETWORK_TIMEOUT_SPINS {
            if self.common.read_u8(DEVICE_STATUS_OFFSET)? == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        if self.common.read_u8(DEVICE_STATUS_OFFSET)? != 0 {
            return Err(Error::DeviceResetTimeout);
        }

        self.common
            .write_u8(DEVICE_STATUS_OFFSET, VIRTIO_STATUS_ACKNOWLEDGE)?;
        self.common.write_u8(
            DEVICE_STATUS_OFFSET,
            VIRTIO_STATUS_ACKNOWLEDGE | VIRTIO_STATUS_DRIVER,
        )?;

        self.common.write_u32(DEVICE_FEATURE_SELECT_OFFSET, 0)?;
        let device_features_low = self.common.read_u32(DEVICE_FEATURE_OFFSET)?;
        self.common.write_u32(DEVICE_FEATURE_SELECT_OFFSET, 1)?;
        let device_features_high = self.common.read_u32(DEVICE_FEATURE_OFFSET)?;
        if device_features_low & VIRTIO_NET_FEATURE_MAC == 0
            || device_features_high & VIRTIO_FEATURE_VERSION_1 == 0
        {
            return Err(Error::FeatureNotSupported);
        }

        self.common.write_u32(DRIVER_FEATURE_SELECT_OFFSET, 0)?;
        self.common
            .write_u32(DRIVER_FEATURE_OFFSET, VIRTIO_NET_FEATURE_MAC)?;
        self.common.write_u32(DRIVER_FEATURE_SELECT_OFFSET, 1)?;
        self.common
            .write_u32(DRIVER_FEATURE_OFFSET, VIRTIO_FEATURE_VERSION_1)?;
        self.common.write_u8(
            DEVICE_STATUS_OFFSET,
            VIRTIO_STATUS_ACKNOWLEDGE | VIRTIO_STATUS_DRIVER | VIRTIO_STATUS_FEATURES_OK,
        )?;
        if self.common.read_u8(DEVICE_STATUS_OFFSET)? & VIRTIO_STATUS_FEATURES_OK == 0 {
            return Err(Error::FeatureNegotiationFailed);
        }

        self.mac = self.read_mac_address()?;
        if self.mac == [0; 6] || self.mac[0] & 1 != 0 {
            return Err(Error::InvalidMacAddress);
        }

        let frames = platform::allocate_dma_frames::<DMA_FRAME_COUNT>(hhdm_offset)?;
        self.rx_queue = VirtQueue::setup(
            self.common,
            self.notify,
            RX_QUEUE_INDEX,
            [frames[0], frames[1], frames[2]],
            self.notify_multiplier,
        )?;
        self.tx_queue = VirtQueue::setup(
            self.common,
            self.notify,
            TX_QUEUE_INDEX,
            [frames[3], frames[4], frames[5]],
            self.notify_multiplier,
        )?;
        for (index, frame) in frames[6..6 + RX_BUFFER_COUNT].iter().enumerate() {
            self.rx_buffers[index] = *frame;
            let descriptor = self.rx_queue.frames[0].virtual_address as *mut VirtqDescriptor;
            unsafe {
                ptr::write_volatile(
                    descriptor.add(index),
                    VirtqDescriptor {
                        address: frame.physical,
                        length: PAGE_SIZE as u32,
                        flags: VIRTQ_DESC_F_WRITE,
                        next: 0,
                    },
                );
            }
            self.rx_queue.add_available(index as u16);
        }
        self.tx_buffer = frames[DMA_FRAME_COUNT - 1];

        self.common.write_u8(
            DEVICE_STATUS_OFFSET,
            VIRTIO_STATUS_ACKNOWLEDGE
                | VIRTIO_STATUS_DRIVER
                | VIRTIO_STATUS_FEATURES_OK
                | VIRTIO_STATUS_DRIVER_OK,
        )?;
        self.rx_queue.notify(self.notify, self.notify_multiplier)?;
        Ok(())
    }

    fn read_mac_address(&self) -> Result<[u8; 6], Error> {
        for _ in 0..8 {
            let generation_before = self.common.read_u8(DEVICE_CONFIG_GENERATION_OFFSET)?;
            let mut mac = [0; 6];
            for (index, byte) in mac.iter_mut().enumerate() {
                *byte = self.device_config.read_u8(index)?;
            }
            let generation_after = self.common.read_u8(DEVICE_CONFIG_GENERATION_OFFSET)?;
            if generation_before == generation_after {
                return Ok(mac);
            }
        }
        Err(Error::InvalidMacAddress)
    }
}

#[cfg(feature = "qemu-virtio-net-test")]
fn build_echo_frame(
    source_mac: [u8; 6],
    destination_mac: [u8; 6],
    output: &mut [u8; 60],
) -> Result<usize, Error> {
    os_kernel::network::build_udp_ipv4_frame(
        output,
        source_mac,
        destination_mac,
        TEST_LOCAL_IP,
        TEST_PEER_IP,
        12345,
        54321,
        b"OS-VIRTIO-UDP-v1",
    )
    .map_err(|_| Error::NetworkPacketInvalid)
}

pub fn initialize(hhdm_offset: u64) -> Result<Option<VirtioNet>, Error> {
    platform::initialize(hhdm_offset)
}

fn size_of<T>() -> usize {
    core::mem::size_of::<T>()
}
