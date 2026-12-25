#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use hello_user::syscall::{
    FileError, TcpSocket, TlsSession, UdpSocket, dns_abi_version, dns_resolve, socket_abi_version,
    tls_abi_version,
};
use os_abi::{
    DNS_ABI_VERSION, SOCKET_ABI_VERSION, SocketAddressV4, TLS_ABI_VERSION, TLS_PROFILE_TLS13_ONLY,
    syscall as abi_syscall,
};

const LOCAL_PORT: u16 = 4244;
const REMOTE_ADDRESS: [u8; 4] = [10, 0, 2, 5];
const REMOTE_PORT: u16 = 5002;
const REQUEST: &[u8] = b"socket-ping";
const OVERSIZED_REPLY_LENGTH: usize = b"long-reply".len();
const REPLY: &[u8] = b"socket-pong";

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    if tls_abi_version().ok() != Some(TLS_ABI_VERSION) {
        exit(31);
    }
    let tls = match TlsSession::open(TLS_PROFILE_TLS13_ONLY) {
        Ok(session) => session,
        Err(_) => exit(32),
    };
    if tls.close().is_err() {
        exit(33);
    }
    write(b"Ring 3: TLS ABI v1 profile/open/close passed\r\n");

    if dns_abi_version().ok() != Some(DNS_ABI_VERSION) {
        exit(22);
    }
    if dns_resolve("example.test").ok() != Some([192, 0, 2, 123]) {
        exit(23);
    }
    write(b"Ring 3: DNS ABI v1 A-record resolution passed\r\n");

    let mut tcp = match TcpSocket::open() {
        Ok(socket) => socket,
        Err(_) => exit(24),
    };
    let tcp_remote = SocketAddressV4::new([10, 0, 2, 5], 80);
    let mut tcp_connected = false;
    for _ in 0..300 {
        match tcp.connect(&tcp_remote) {
            Ok(true) => {
                tcp_connected = true;
                break;
            }
            Ok(false) => sleep_one_tick(),
            Err(_) => exit(25),
        }
    }
    if !tcp_connected {
        exit(26);
    }
    let tcp_request = b"tcp-ping";
    if tcp.send(tcp_request).ok() != Some(tcp_request.len()) {
        exit(27);
    }
    let mut tcp_reply = [0; 32];
    let mut tcp_received = false;
    for _ in 0..300 {
        match tcp.receive(&mut tcp_reply) {
            Ok(length) if length == b"tcp-pong".len() && &tcp_reply[..length] == b"tcp-pong" => {
                tcp_received = true;
                break;
            }
            Ok(_) => {}
            Err(FileError::WouldBlock) => sleep_one_tick(),
            Err(_) => exit(28),
        }
    }
    if !tcp_received {
        exit(29);
    }
    if tcp.close().is_err() {
        exit(30);
    }
    write(b"Ring 3: minimal TCP handshake/data/close passed\r\n");

    if socket_abi_version().ok() != Some(SOCKET_ABI_VERSION) {
        exit(1);
    }

    let mut socket = match UdpSocket::open() {
        Ok(socket) => socket,
        Err(_) => exit(2),
    };
    let local_address = SocketAddressV4::new([0; 4], LOCAL_PORT);
    if socket.bind(&local_address).is_err() {
        exit(3);
    }

    let mut competing_socket = match UdpSocket::open() {
        Ok(socket) => socket,
        Err(_) => exit(4),
    };
    if competing_socket.bind(&local_address) != Err(FileError::Busy)
        || competing_socket.close().is_err()
    {
        exit(5);
    }

    let mut source = SocketAddressV4::default();
    let mut required_length = 0;
    if socket.receive_from(&mut source, &mut [], &mut required_length) != Err(FileError::WouldBlock)
    {
        exit(6);
    }

    let destination = SocketAddressV4::new(REMOTE_ADDRESS, REMOTE_PORT);
    let mut sent = false;
    for _ in 0..300 {
        match socket.send_to(&destination, REQUEST) {
            Ok(length) if length == REQUEST.len() => {
                sent = true;
                break;
            }
            Err(FileError::WouldBlock) => sleep_one_tick(),
            _ => exit(7),
        }
    }
    if !sent {
        exit(8);
    }

    let mut short_buffer = [0; 4];
    let mut received_oversized = false;
    for _ in 0..300 {
        source = SocketAddressV4::default();
        required_length = 0;
        match socket.receive_from(&mut source, &mut short_buffer, &mut required_length) {
            Err(FileError::MessageTooLarge) if required_length == OVERSIZED_REPLY_LENGTH => {
                received_oversized = true;
                break;
            }
            Err(FileError::WouldBlock) => sleep_one_tick(),
            _ => exit(9),
        }
    }
    if !received_oversized {
        exit(10);
    }

    let mut reply_buffer = [0; 32];
    let mut received_reply = false;
    for _ in 0..300 {
        source = SocketAddressV4::default();
        required_length = 0;
        match socket.receive_from(&mut source, &mut reply_buffer, &mut required_length) {
            Ok(length)
                if length == REPLY.len()
                    && required_length == REPLY.len()
                    && &reply_buffer[..length] == REPLY
                    && source.address == REMOTE_ADDRESS
                    && source.port() == REMOTE_PORT =>
            {
                received_reply = true;
                break;
            }
            Err(FileError::WouldBlock) => sleep_one_tick(),
            _ => exit(11),
        }
    }
    if !received_reply {
        exit(12);
    }

    write(b"Ring 3: UDP socket ABI v1 send/receive passed\r\n");
    // Leave the bound socket open so a subsequent run verifies exit cleanup.
    core::mem::forget(socket);
    exit(0)
}

fn sleep_one_tick() {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::SLEEP => result,
            in("rdi") 1u64,
            options(nostack)
        );
    }
    if result != 0 {
        exit(13);
    }
}

fn write(message: &[u8]) {
    let result: u64;
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") abi_syscall::WRITE => result,
            in("rdi") message.as_ptr() as u64,
            in("rsi") message.len() as u64,
            options(nostack)
        );
    }
    if result as i64 != message.len() as i64 {
        exit(14);
    }
}

fn exit(status: u64) -> ! {
    unsafe {
        asm!(
            "int 0x80",
            in("rax") abi_syscall::EXIT,
            in("rdi") status,
            options(noreturn, nostack)
        );
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo<'_>) -> ! {
    exit(255)
}
