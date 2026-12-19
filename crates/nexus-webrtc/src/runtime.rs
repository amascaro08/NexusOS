// NexusOS — GPL-3.0-only.
//! The async runtime handed to webrtc-rs: the library's own, with a few changes.
//!
//! * Apple: each UDP socket is marked as interactive video (`SO_NET_SERVICE_TYPE`), the
//!   class Apple's network stack and Wi-Fi driver give real-time streams, instead of
//!   best effort.
//! * Apple: threads that run a connection are raised to the user-interactive class, so
//!   the scheduler never treats packet handling as background work.
//! * Linux: each UDP socket asks for a large receive buffer. Linux gives a socket
//!   about 208 KB by default, and Wi-Fi packets count at two to three times their size
//!   against it, so one keyframe burst (a few hundred kilobytes arriving at Wi-Fi speed)
//!   overflows it if the receiving thread is a few milliseconds late. The kernel then
//!   drops packets, the stream waits for resends or a new keyframe, and the picture
//!   stutters. iOS and macOS start sockets with several times more room. Outgoing
//!   packets (resend requests, receiver reports) are also marked as video (DSCP AF41), so
//!   the Wi-Fi driver sends them in its video queue.
use std::fmt;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use webrtc::runtime::{
    AsyncInterval, AsyncTcpListener, AsyncTcpStream, AsyncUdpSocket, JoinHandle, Runtime,
};

pub(crate) struct NexusRuntime(Arc<dyn Runtime>);

impl NexusRuntime {
    /// `None` when webrtc-rs was built without a runtime.
    pub(crate) fn shared() -> Option<Arc<dyn Runtime>> {
        webrtc::runtime::default_runtime().map(|inner| Arc::new(Self(inner)) as Arc<dyn Runtime>)
    }
}

impl fmt::Debug for NexusRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("NexusRuntime").field(&self.0).finish()
    }
}

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

fn interactive(future: BoxFuture<()>) -> BoxFuture<()> {
    Box::pin(async move {
        raise_thread_priority();
        future.await;
    })
}

impl Runtime for NexusRuntime {
    fn spawn(&self, future: BoxFuture<()>) -> Box<dyn JoinHandle> {
        self.0.spawn(interactive(future))
    }

    fn spawn_reactor(&self, pool: usize, future: BoxFuture<()>) -> Box<dyn JoinHandle> {
        self.0.spawn_reactor(pool, interactive(future))
    }

    fn wrap_udp_socket(&self, socket: std::net::UdpSocket) -> io::Result<Arc<dyn AsyncUdpSocket>> {
        mark_interactive_video(&socket);
        self.0.wrap_udp_socket(socket)
    }

    fn wrap_tcp_listener(
        &self,
        listener: std::net::TcpListener,
    ) -> io::Result<Arc<dyn AsyncTcpListener>> {
        self.0.wrap_tcp_listener(listener)
    }

    fn connect_tcp<'a>(
        &'a self,
        remote_addr: SocketAddr,
    ) -> Pin<Box<dyn Future<Output = io::Result<Arc<dyn AsyncTcpStream>>> + Send + 'a>> {
        self.0.connect_tcp(remote_addr)
    }

    fn resolve_host<'a>(
        &'a self,
        host: &'a str,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<SocketAddr>>> + Send + 'a>> {
        self.0.resolve_host(host)
    }

    fn now(&self) -> Instant {
        self.0.now()
    }

    fn sleep(&self, duration: Duration) -> BoxFuture<()> {
        self.0.sleep(duration)
    }

    fn interval(&self, period: Duration) -> Box<dyn AsyncInterval> {
        self.0.interval(period)
    }

    fn block_on(&self, future: Pin<Box<dyn Future<Output = ()> + '_>>) {
        self.0.block_on(future);
    }

    fn yield_now(&self) -> BoxFuture<()> {
        self.0.yield_now()
    }

    fn name(&self) -> &'static str {
        "nexus"
    }
}

/// Raises the calling thread to the user-interactive scheduling class (Apple only).
pub(crate) fn raise_thread_priority() {
    #[cfg(target_vendor = "apple")]
    // SAFETY: changes only the calling thread's scheduling class.
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
}

/// `SO_NET_SERVICE_TYPE` and `NET_SERVICE_TYPE_VI` from Apple's `<sys/socket.h>`.
#[cfg(target_vendor = "apple")]
const SO_NET_SERVICE_TYPE: libc::c_int = 0x1116;
#[cfg(target_vendor = "apple")]
const NET_SERVICE_TYPE_VI: libc::c_int = 3;

/// Receive buffer each stream socket asks for. The kernel caps it at
/// `net.core.rmem_max` (4 MiB on many desktop distributions, 208 KB on some).
#[cfg(target_os = "linux")]
pub const RECEIVE_BUFFER_BYTES: libc::c_int = 4 * 1024 * 1024;

/// Below this the socket can still overflow on a keyframe burst; logged as a warning.
#[cfg(target_os = "linux")]
const RECEIVE_BUFFER_WARN_BYTES: libc::c_int = 1024 * 1024;

/// DSCP AF41 (interactive video) in the IPv4 TOS byte.
#[cfg(target_os = "linux")]
const TOS_AF41: libc::c_int = 0x88;

#[cfg(target_os = "linux")]
fn int_option(fd: libc::c_int, level: libc::c_int, name: libc::c_int) -> Option<libc::c_int> {
    let mut value: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: a valid open socket and a correctly sized int option.
    let result = unsafe {
        libc::getsockopt(
            fd,
            level,
            name,
            std::ptr::addr_of_mut!(value).cast(),
            &mut len,
        )
    };
    (result == 0).then_some(value)
}

#[cfg(target_os = "linux")]
fn set_int_option(
    fd: libc::c_int,
    level: libc::c_int,
    name: libc::c_int,
    value: libc::c_int,
) -> io::Result<()> {
    // SAFETY: a valid open socket and a correctly sized int option.
    let result = unsafe {
        libc::setsockopt(
            fd,
            level,
            name,
            std::ptr::addr_of!(value).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Gives a stream socket room for a keyframe burst and marks what it sends as video.
/// Returns the receive buffer the kernel granted (it reports twice the usable size).
#[cfg(target_os = "linux")]
pub fn tune_stream_socket(socket: &std::net::UdpSocket) -> Option<libc::c_int> {
    use std::os::fd::AsRawFd;
    let fd = socket.as_raw_fd();
    let before = int_option(fd, libc::SOL_SOCKET, libc::SO_RCVBUF);
    // SO_RCVBUFFORCE goes past rmem_max but needs CAP_NET_ADMIN; it fails quietly
    // for a normal user, and SO_RCVBUF then gets as close as the system allows.
    if set_int_option(
        fd,
        libc::SOL_SOCKET,
        libc::SO_RCVBUFFORCE,
        RECEIVE_BUFFER_BYTES,
    )
    .is_err()
    {
        let _ = set_int_option(fd, libc::SOL_SOCKET, libc::SO_RCVBUF, RECEIVE_BUFFER_BYTES);
    }
    let after = int_option(fd, libc::SOL_SOCKET, libc::SO_RCVBUF);
    let ipv6 = socket.local_addr().is_ok_and(|a| a.is_ipv6());
    let tos = if ipv6 {
        set_int_option(fd, libc::IPPROTO_IPV6, libc::IPV6_TCLASS, TOS_AF41)
    } else {
        set_int_option(fd, libc::IPPROTO_IP, libc::IP_TOS, TOS_AF41)
    };
    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| {
        let rmem_max = std::fs::read_to_string("/proc/sys/net/core/rmem_max")
            .ok()
            .and_then(|t| t.trim().parse::<u64>().ok());
        let granted = after.unwrap_or_default();
        if granted < RECEIVE_BUFFER_WARN_BYTES {
            tracing::warn!(target: "WebRTC",
                before_bytes = before, granted_bytes = after, rmem_max,
                "stream socket receive buffer is small; a keyframe burst can overflow it and \
                 drop packets (run `nexusos --enable-network-buffers` once to allow 4 MB)");
        } else {
            tracing::info!(target: "WebRTC",
                before_bytes = before, granted_bytes = after, rmem_max,
                video_marking = tos.is_ok(),
                "stream socket receive buffer enlarged for keyframe bursts");
        }
    });
    after
}

/// Marks a socket's traffic as interactive video. Best effort: a refusal is logged and
/// the socket works as before.
fn mark_interactive_video(socket: &std::net::UdpSocket) {
    #[cfg(target_os = "linux")]
    tune_stream_socket(socket);
    #[cfg(target_vendor = "apple")]
    {
        use std::os::fd::AsRawFd;
        let value = NET_SERVICE_TYPE_VI;
        // SAFETY: a valid open socket and a correctly sized int option.
        let result = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                SO_NET_SERVICE_TYPE,
                std::ptr::addr_of!(value).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
        if result != 0 {
            tracing::warn!(
                target: "WebRTC",
                error = %io::Error::last_os_error(),
                "could not mark the socket as interactive video"
            );
        } else {
            static LOGGED: std::sync::Once = std::sync::Once::new();
            LOGGED.call_once(|| {
                tracing::info!(target: "WebRTC", "video sockets marked as interactive video");
            });
        }
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "linux")))]
    let _ = socket;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn stream_sockets_get_a_bigger_receive_buffer() {
        use std::os::fd::AsRawFd;
        let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let before = int_option(socket.as_raw_fd(), libc::SOL_SOCKET, libc::SO_RCVBUF).unwrap();
        let granted = tune_stream_socket(&socket).unwrap();
        // Never smaller; larger whenever the system's limit allows more than the default.
        assert!(granted >= before, "{granted} < {before}");
        let max = std::fs::read_to_string("/proc/sys/net/core/rmem_max")
            .ok()
            .and_then(|t| t.trim().parse::<libc::c_int>().ok())
            .unwrap_or(0);
        if max > before / 2 {
            assert!(
                granted > before,
                "{granted} <= {before} with rmem_max {max}"
            );
        }
        assert_eq!(
            int_option(socket.as_raw_fd(), libc::IPPROTO_IP, libc::IP_TOS),
            Some(TOS_AF41)
        );
    }

    #[test]
    fn wraps_the_stock_runtime_and_still_binds_sockets() {
        let runtime = NexusRuntime::shared().expect("webrtc-rs runtime");
        assert_eq!(runtime.name(), "nexus");
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        tokio.block_on(async {
            let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            let wrapped = runtime.wrap_udp_socket(socket).unwrap();
            assert!(wrapped.local_addr().is_ok());
            let (tx, rx) = tokio::sync::oneshot::channel();
            let _handle = runtime.spawn(Box::pin(async move {
                let _ = tx.send(());
            }));
            rx.await.unwrap();
        });
    }
}
