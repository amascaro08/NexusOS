// NexusOS — GPL-3.0-only.
//! The async runtime handed to webrtc-rs: the library's own, with two changes for
//! Apple devices.
//!
//! * Each UDP socket is marked as interactive video (`SO_NET_SERVICE_TYPE`), the
//!   class Apple's network stack and Wi-Fi driver give real-time streams, instead of
//!   best effort.
//! * Threads that run a connection are raised to the user-interactive class, so the
//!   scheduler never treats packet handling as background work.
//!
//! Everywhere else it is the stock runtime, untouched.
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

/// Marks a socket's traffic as interactive video. Best effort: a refusal is logged and
/// the socket works as before.
fn mark_interactive_video(socket: &std::net::UdpSocket) {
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
    #[cfg(not(target_vendor = "apple"))]
    let _ = socket;
}

#[cfg(test)]
mod tests {
    use super::*;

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
