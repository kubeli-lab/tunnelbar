//! Port forwards to Kubernetes: Forwards, Resolved pod resolution, Desired and Actual states.
//! The engine came from Kubeport and is kept to what this app runs, plus `HeldPort` (a local port
//! that the caller picked and holds until the Manager adopts it): it has its own `Config` and
//! `Manager`, reached as `tunnelbar_core::forward::*` and never from the crate root.
//!
//! Unlike the rest of this crate, the engine is async and needs a tokio runtime.

pub mod catalog;
pub mod cluster;
pub mod config;
// A `forward` module inside `forward`: the file keeps the name it has in Kubeport.
#[allow(clippy::module_inception)]
mod forward;
pub mod manager;
mod peer;
pub mod resolve;
pub mod shell_env;
pub mod state;

/// Whether something answers on `port` on either loopback address. It asks by connecting, not by
/// binding: a bind that is dropped at once makes the next bind of the same port fail for a moment
/// on macOS, which is what this module's tests must not do to the port they hand out.
#[cfg(test)]
fn listened_on(port: u16) -> bool {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
    use std::time::Duration;
    [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ]
    .into_iter()
    .any(|ip| {
        TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_millis(200)).is_ok()
    })
}

/// A local port no other test of this process is given, free on both loopback addresses.
///
/// A test that names a port before the engine binds it cannot ask the kernel for one (`bind` on
/// port 0, then drop): the kernel hands a freed port to the next caller, which is another test
/// running in parallel, and the engine then finds it taken. These ports come from a range below
/// the one the kernel hands out, one at a time, so two tests never get the same one.
#[cfg(test)]
pub(crate) fn unique_port() -> u16 {
    use std::sync::atomic::{AtomicU16, Ordering};
    const FIRST: u16 = 20_000;
    const COUNT: u16 = 10_000;
    // Another process of the same run (a second test binary) starts elsewhere in the range.
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let start = (std::process::id() % u32::from(COUNT)) as u16;
    loop {
        let step = NEXT.fetch_add(1, Ordering::Relaxed);
        let port = FIRST + (start + step) % COUNT;
        if !listened_on(port) {
            return port;
        }
    }
}

/// Tests name ports 1, 2, 3…; each test thread gets its own free port per name, so tests
/// running in parallel never share a local port, while equal names still compete.
#[cfg(test)]
pub(crate) fn test_port(name: u16) -> u16 {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local!(static PORTS: RefCell<HashMap<u16, u16>> = RefCell::default());
    PORTS.with(|ports| *ports.borrow_mut().entry(name).or_insert_with(unique_port))
}

pub use config::{Config, Forward, IdleTimeout, Target};
pub use forward::HeldPort;
pub use manager::{Manager, Statuses};
pub use shell_env::login_shell_env;
pub use state::{ForwardStatus, RealState, Reason};
