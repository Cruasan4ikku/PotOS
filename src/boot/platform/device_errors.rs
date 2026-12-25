use crate::{hda, network_runtime, serial, virtio_blk, virtio_net};

pub(crate) fn report_hda_error(error: hda::Error) {
    let message = match error {
        hda::Error::Pci(os_kernel::pci::Error::OutputBufferTooSmall) => {
            "Audio: PCI discovery buffer is too small\r\n"
        }
        hda::Error::Pci(
            os_kernel::pci::Error::InvalidCapabilityChain
            | os_kernel::pci::Error::InvalidVirtioCapability
            | os_kernel::pci::Error::MissingVirtioCapability,
        ) => "Audio: PCI discovery failed\r\n",
        hda::Error::Paging(_) => "Audio: HDA MMIO mapping failed\r\n",
        hda::Error::Memory(_) => "Audio: HDA DMA frame allocation failed\r\n",
        hda::Error::AllocatorUnavailable => "Audio: frame allocator is unavailable\r\n",
        hda::Error::OutOfMemory => "Audio: not enough memory for codec command rings\r\n",
        hda::Error::MultipleControllers => "Audio: multiple HDA controllers are unsupported\r\n",
        hda::Error::InvalidBar => "Audio: HDA controller has an invalid BAR\r\n",
        hda::Error::InvalidDmaAddress => "Audio: HDA DMA address is invalid\r\n",
        hda::Error::DmaRollbackFailed => "Audio: HDA DMA frame rollback failed\r\n",
        hda::Error::InvalidMmioRegion => "Audio: HDA controller has an invalid MMIO region\r\n",
        hda::Error::MmioMapRollbackFailed => "Audio: HDA MMIO rollback failed\r\n",
        hda::Error::ResetTimeout => "Audio: HDA controller reset timed out\r\n",
        hda::Error::NoOutputStreams => "Audio: HDA controller has no output streams\r\n",
        hda::Error::CorbRirbUnsupported => "Audio: HDA codec command rings are unsupported\r\n",
        hda::Error::DmaStartTimeout => "Audio: HDA codec DMA rings did not start\r\n",
        hda::Error::DmaStopTimeout => "Audio: HDA codec DMA rings did not stop\r\n",
        hda::Error::CodecCommandTimeout => "Audio: HDA codec command timed out\r\n",
        hda::Error::CodecCommandQueueFull => "Audio: HDA codec command ring is full\r\n",
        hda::Error::CodecResponseMismatch => "Audio: HDA codec response did not match request\r\n",
        hda::Error::InvalidCodecNodeRange => "Audio: HDA codec returned an invalid node range\r\n",
        hda::Error::NoAudioFunctionGroup => "Audio: HDA codec has no audio function group\r\n",
        hda::Error::InvalidConnectionList => {
            "Audio: HDA codec returned an invalid connection list\r\n"
        }
        hda::Error::NoOutputRoute => "Audio: HDA codec has no usable output route\r\n",
        hda::Error::StreamResetTimeout => "Audio: HDA output stream reset timed out\r\n",
        hda::Error::StreamStopTimeout => "Audio: HDA output stream did not stop\r\n",
        hda::Error::StreamFifoError => "Audio: HDA playback stopped after a FIFO underrun\r\n",
        hda::Error::StreamDescriptorError => {
            "Audio: HDA playback stopped after a descriptor error\r\n"
        }
        hda::Error::TooManyDmaFrames => "Audio: HDA DMA frame request exceeds its bound\r\n",
        hda::Error::PlaybackAlreadyStarted => "Audio: HDA playback ring is already active\r\n",
    };
    serial::write_str(message);
}

pub(crate) fn report_virtio_blk_error(error: virtio_blk::Error) {
    let message = match error {
        virtio_blk::Error::Pci(os_kernel::pci::Error::InvalidCapabilityChain) => {
            "VirtIO block: malformed PCI capability chain\r\n"
        }
        virtio_blk::Error::Pci(os_kernel::pci::Error::InvalidVirtioCapability) => {
            "VirtIO block: malformed PCI transport capability\r\n"
        }
        virtio_blk::Error::Pci(os_kernel::pci::Error::MissingVirtioCapability) => {
            "VirtIO block: required PCI transport capability is missing\r\n"
        }
        virtio_blk::Error::Pci(os_kernel::pci::Error::OutputBufferTooSmall) => {
            "VirtIO block: PCI discovery buffer is too small\r\n"
        }
        virtio_blk::Error::Paging(_) => "VirtIO block: MMIO mapping failed\r\n",
        virtio_blk::Error::Memory(_) => "VirtIO block: DMA frame allocation failed\r\n",
        virtio_blk::Error::AllocatorUnavailable => {
            "VirtIO block: frame allocator is unavailable\r\n"
        }
        virtio_blk::Error::OutOfMemory => "VirtIO block: out of memory\r\n",
        virtio_blk::Error::MultipleDevices => {
            "VirtIO block: multiple matching devices are unsupported\r\n"
        }
        virtio_blk::Error::InvalidBar => "VirtIO block: invalid PCI BAR\r\n",
        virtio_blk::Error::InvalidMmioRegion => "VirtIO block: invalid MMIO capability region\r\n",
        virtio_blk::Error::MmioMapRollbackFailed => {
            "VirtIO block: MMIO mapping rollback failed\r\n"
        }
        virtio_blk::Error::DmaRollbackFailed => "VirtIO block: DMA allocation rollback failed\r\n",
        virtio_blk::Error::DmaAddressInvalid => "VirtIO block: invalid DMA address\r\n",
        virtio_blk::Error::DeviceResetTimeout => "VirtIO block: device reset timed out\r\n",
        virtio_blk::Error::FeatureNotSupported => {
            "VirtIO block: VERSION_1 feature is not supported\r\n"
        }
        virtio_blk::Error::FeatureNegotiationFailed => {
            "VirtIO block: feature negotiation failed\r\n"
        }
        virtio_blk::Error::InvalidQueue => "VirtIO block: invalid virtqueue size\r\n",
        virtio_blk::Error::QueueEnableFailed => "VirtIO block: virtqueue could not be enabled\r\n",
        virtio_blk::Error::CapacityUnavailable => "VirtIO block: capacity is zero or changing\r\n",
        virtio_blk::Error::RequestTimeout => "VirtIO block: block request timed out\r\n",
        virtio_blk::Error::RequestChainCorrupted => {
            "VirtIO block: invalid virtqueue completion\r\n"
        }
        virtio_blk::Error::RequestFailed(_) => "VirtIO block: device rejected a block request\r\n",
        virtio_blk::Error::ReadOnly => "VirtIO block: device is read-only\r\n",
        virtio_blk::Error::FlushNotSupported => {
            "VirtIO block: device does not support durable flushes\r\n"
        }
        virtio_blk::Error::SectorOutOfRange => "VirtIO block: requested sector is out of range\r\n",
        #[cfg(feature = "qemu-virtio-blk-test")]
        virtio_blk::Error::DataMismatch => "VirtIO block: block I/O verification failed\r\n",
    };
    serial::write_str(message);
}

pub(crate) fn report_virtio_net_error(error: virtio_net::Error) {
    let message = match error {
        virtio_net::Error::Pci(os_kernel::pci::Error::OutputBufferTooSmall) => {
            "VirtIO net: PCI discovery buffer is too small\r\n"
        }
        virtio_net::Error::Pci(
            os_kernel::pci::Error::InvalidCapabilityChain
            | os_kernel::pci::Error::InvalidVirtioCapability
            | os_kernel::pci::Error::MissingVirtioCapability,
        ) => "VirtIO net: malformed or missing PCI transport capability\r\n",
        virtio_net::Error::Paging(_) => "VirtIO net: MMIO mapping failed\r\n",
        virtio_net::Error::Memory(_) => "VirtIO net: DMA frame allocation failed\r\n",
        virtio_net::Error::AllocatorUnavailable => "VirtIO net: frame allocator is unavailable\r\n",
        virtio_net::Error::OutOfMemory => "VirtIO net: out of memory\r\n",
        virtio_net::Error::MultipleDevices => {
            "VirtIO net: multiple matching devices are unsupported\r\n"
        }
        virtio_net::Error::InvalidBar => "VirtIO net: invalid PCI BAR\r\n",
        virtio_net::Error::InvalidMmioRegion => "VirtIO net: invalid MMIO capability region\r\n",
        virtio_net::Error::MmioMapRollbackFailed => "VirtIO net: MMIO mapping rollback failed\r\n",
        virtio_net::Error::DmaRollbackFailed => "VirtIO net: DMA allocation rollback failed\r\n",
        virtio_net::Error::DmaAddressInvalid => "VirtIO net: invalid DMA address\r\n",
        virtio_net::Error::DeviceResetTimeout => "VirtIO net: device reset timed out\r\n",
        virtio_net::Error::FeatureNotSupported => {
            "VirtIO net: required features are not supported\r\n"
        }
        virtio_net::Error::FeatureNegotiationFailed => "VirtIO net: feature negotiation failed\r\n",
        virtio_net::Error::InvalidQueue => "VirtIO net: invalid virtqueue size\r\n",
        virtio_net::Error::QueueEnableFailed => "VirtIO net: virtqueue could not be enabled\r\n",
        virtio_net::Error::QueueTimeout => "VirtIO net: virtqueue operation timed out\r\n",
        virtio_net::Error::QueueCompletionInvalid => "VirtIO net: invalid virtqueue completion\r\n",
        virtio_net::Error::InvalidMacAddress => "VirtIO net: invalid MAC address\r\n",
        virtio_net::Error::InvalidFrame => "VirtIO net: invalid Ethernet frame\r\n",
        virtio_net::Error::FrameTooLarge => "VirtIO net: Ethernet frame is too large\r\n",
        #[cfg(feature = "qemu-virtio-net-test")]
        virtio_net::Error::NetworkPacketInvalid => "VirtIO net: invalid IPv4/UDP test packet\r\n",
        #[cfg(feature = "qemu-virtio-net-test")]
        virtio_net::Error::NetworkArpTimeout => "VirtIO net: test peer was not resolved by ARP\r\n",
        #[cfg(feature = "qemu-virtio-net-test")]
        virtio_net::Error::NetworkEchoTimeout => {
            "VirtIO net: echoed test frame was not received\r\n"
        }
    };
    serial::write_str(message);
}

pub(crate) fn report_network_runtime_error(error: network_runtime::Error) {
    match error {
        network_runtime::Error::Device(error) => report_virtio_net_error(error),
        network_runtime::Error::Packet => {
            serial::write_str("Network: failed to process a received frame\r\n");
        }
        network_runtime::Error::AlreadyInitialized => {
            serial::write_str("Network: shared runtime was already initialized\r\n");
        }
        network_runtime::Error::NotInitialized => {
            serial::write_str("Network: shared runtime is not initialized\r\n");
        }
        network_runtime::Error::NotOnline => {
            serial::write_str("Network: VirtIO-net is unavailable\r\n");
        }
        network_runtime::Error::NoDhcpTransaction => {
            serial::write_str("Network: no DHCP transaction is active\r\n");
        }
        network_runtime::Error::DhcpAlreadyActive => {
            serial::write_str("Network: a DHCP transaction is already active\r\n");
        }
        network_runtime::Error::DhcpTransactionMismatch => {
            serial::write_str("Network: DHCP transaction does not match\r\n");
        }
        network_runtime::Error::UdpPayloadTooLarge => {
            serial::write_str("Network: UDP payload exceeds the endpoint limit\r\n");
        }
        network_runtime::Error::InvalidSocketAddress => {
            serial::write_str("Network: invalid socket bind address\r\n");
        }
        network_runtime::Error::InvalidDnsName => {
            serial::write_str("Network: invalid DNS name\r\n");
        }
        network_runtime::Error::DnsTimeout => {
            serial::write_str("Network: DNS resolution timed out\r\n");
        }
        network_runtime::Error::Endpoint(os_kernel::network::Error::InvalidUdpEndpoint) => {
            serial::write_str("Network: invalid UDP endpoint\r\n");
        }
        network_runtime::Error::Endpoint(os_kernel::network::Error::UdpPortInUse) => {
            serial::write_str("Network: UDP port is already in use\r\n");
        }
        network_runtime::Error::Endpoint(os_kernel::network::Error::UdpEndpointTableFull) => {
            serial::write_str("Network: UDP endpoint table is full\r\n");
        }
        network_runtime::Error::Endpoint(_) => {
            serial::write_str("Network: UDP endpoint operation failed\r\n");
        }
        network_runtime::Error::Socket(os_kernel::network::UdpSocketError::InvalidOwner) => {
            serial::write_str("Network: invalid socket owner\r\n");
        }
        network_runtime::Error::Socket(os_kernel::network::UdpSocketError::InvalidHandle) => {
            serial::write_str("Network: invalid socket handle\r\n");
        }
        network_runtime::Error::Socket(os_kernel::network::UdpSocketError::TableFull) => {
            serial::write_str("Network: socket table is full\r\n");
        }
        network_runtime::Error::Socket(os_kernel::network::UdpSocketError::AlreadyBound) => {
            serial::write_str("Network: socket is already bound\r\n");
        }
        network_runtime::Error::Socket(os_kernel::network::UdpSocketError::NotBound) => {
            serial::write_str("Network: socket is not bound\r\n");
        }
    }
}
