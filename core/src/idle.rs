//! Spots a Tunnel that carries no traffic, from the metrics `cloudflared` serves about itself.
//!
//! A Tunnel is idle while its request counter does not move and nothing is in flight (a long
//! WebSocket or stream counts as traffic). Requests that Cloudflare Access turns away never reach
//! `cloudflared`, so a stranger knocking on a protected hostname does not keep a Tunnel alive.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The timeouts a user can pick, in minutes; 0 = never. A tunnel may hold another value (an
/// older setting): the pickers add it.
pub const CHOICES_MINUTES: [u32; 6] = [0, 5, 15, 30, 60, 120];

/// What one look at `/metrics` shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    /// Requests proxied since `cloudflared` started.
    pub requests: f64,
    /// A request or a stream is open right now.
    pub busy: bool,
}

/// Reads the Prometheus text `cloudflared` serves. `None` if it is not `cloudflared` metrics.
pub fn parse_metrics(text: &str) -> Option<Reading> {
    let (mut requests, mut open, mut seen) = (0.0, 0.0, false);
    for line in text.lines().filter(|l| l.starts_with("cloudflared_")) {
        seen = true;
        let name = line.split(['{', ' ']).next().unwrap_or("");
        let value = line
            .rsplit(' ')
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
        match name {
            "cloudflared_tunnel_total_requests" => requests += value,
            "cloudflared_tunnel_concurrent_requests_per_tunnel"
            | "cloudflared_tunnel_active_streams" => open += value,
            _ => {}
        }
    }
    seen.then_some(Reading {
        requests,
        busy: open > 0.0,
    })
}

/// Metrics of a local `cloudflared` process, served on `127.0.0.1:<port>`.
pub fn fetch_local(port: u16) -> Option<Reading> {
    let mut response = crate::http::agent(Duration::from_secs(3), false)
        .get(format!("http://127.0.0.1:{port}/metrics"))
        .call()
        .ok()?;
    parse_metrics(&response.body_mut().read_to_string().ok()?)
}

struct Seen {
    requests: f64,
    since: Instant,
}

/// How long each Tunnel has been idle.
#[derive(Default)]
pub struct IdleTracker {
    seen: HashMap<String, Seen>,
}

impl IdleTracker {
    /// Records a reading; returns how long the Tunnel has been without traffic. The clock starts
    /// at the first reading, so a Tunnel that has just started gets its full timeout.
    pub fn observe(&mut self, id: &str, reading: Reading, now: Instant) -> Duration {
        let slot = self.seen.entry(id.to_owned()).or_insert(Seen {
            requests: reading.requests,
            since: now,
        });
        // A counter that moved (or went back to zero after a restart) is traffic too.
        if reading.busy || reading.requests != slot.requests {
            slot.requests = reading.requests;
            slot.since = now;
        }
        now.saturating_duration_since(slot.since)
    }

    pub fn forget(&mut self, id: &str) {
        self.seen.remove(id);
    }

    pub fn clear(&mut self) {
        self.seen.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRICS: &str = "# HELP cloudflared_tunnel_total_requests Number of requests\n\
# TYPE cloudflared_tunnel_total_requests counter\n\
cloudflared_tunnel_total_requests 42\n\
cloudflared_tunnel_concurrent_requests_per_tunnel{tunnel=\"a\"} 0\n\
cloudflared_tunnel_active_streams 0\n\
go_goroutines 12\n";

    #[test]
    fn metrics_are_read_from_the_prometheus_text() {
        assert_eq!(
            parse_metrics(METRICS),
            Some(Reading {
                requests: 42.0,
                busy: false
            })
        );
        let open = METRICS.replace("active_streams 0", "active_streams 2");
        assert!(parse_metrics(&open).unwrap().busy);
        let concurrent = METRICS.replace("{tunnel=\"a\"} 0", "{tunnel=\"a\"} 1");
        assert!(parse_metrics(&concurrent).unwrap().busy);
        // Not cloudflared: no reading, so nothing is ever stopped because of it.
        assert_eq!(parse_metrics("<html>nope</html>"), None);
    }

    #[test]
    fn a_tunnel_is_idle_only_while_nothing_moves() {
        let mut tracker = IdleTracker::default();
        let t0 = Instant::now();
        let quiet = Reading {
            requests: 5.0,
            busy: false,
        };
        assert_eq!(tracker.observe("a", quiet, t0), Duration::ZERO);
        assert_eq!(
            tracker.observe("a", quiet, t0 + Duration::from_secs(600)),
            Duration::from_secs(600)
        );
        // A request arrives: the clock restarts.
        let moved = Reading {
            requests: 6.0,
            busy: false,
        };
        assert_eq!(
            tracker.observe("a", moved, t0 + Duration::from_secs(660)),
            Duration::ZERO
        );
        // An open stream keeps it alive even though the counter is still.
        let busy = Reading {
            requests: 6.0,
            busy: true,
        };
        assert_eq!(
            tracker.observe("a", busy, t0 + Duration::from_secs(2000)),
            Duration::ZERO
        );
        assert_eq!(
            tracker.observe("a", quiet, t0 + Duration::from_secs(2000)),
            Duration::from_secs(0)
        );
    }

    #[test]
    fn a_restarted_counter_counts_as_traffic_and_tunnels_are_tracked_apart() {
        let mut tracker = IdleTracker::default();
        let t0 = Instant::now();
        tracker.observe(
            "a",
            Reading {
                requests: 100.0,
                busy: false,
            },
            t0,
        );
        tracker.observe(
            "b",
            Reading {
                requests: 1.0,
                busy: false,
            },
            t0,
        );
        let later = t0 + Duration::from_secs(300);
        assert_eq!(
            tracker.observe(
                "a",
                Reading {
                    requests: 0.0,
                    busy: false
                },
                later
            ),
            Duration::ZERO
        );
        assert_eq!(
            tracker.observe(
                "b",
                Reading {
                    requests: 1.0,
                    busy: false
                },
                later
            ),
            Duration::from_secs(300)
        );
        tracker.forget("b");
        assert_eq!(
            tracker.observe(
                "b",
                Reading {
                    requests: 1.0,
                    busy: false
                },
                later
            ),
            Duration::ZERO
        );
    }

    #[test]
    fn local_metrics_are_fetched_over_http() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{METRICS}",
                    METRICS.len()
                );
            }
        });
        assert_eq!(fetch_local(port).map(|r| r.requests), Some(42.0));
        // Nothing listens there any more.
        assert_eq!(fetch_local(port), None);
    }
}
