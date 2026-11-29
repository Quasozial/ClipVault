//! Localhost HTTP endpoint CS2 posts its game state to. Minimal HTTP/1.1:
//! `Content-Length` bodies, keep-alive, `200 OK` with no body. Posts without
//! the configured auth token are answered but ignored.

use super::state::{kill_label, Cs2Event, Tracker};
use crate::db::clips::MarkerKind;
use crate::events::{BusEvent, EventBus, Signal, Trigger};
use crate::locks;
use serde_json::Value;
use std::net::SocketAddr;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::SystemTime;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

/// Port in the cfg CS2 reads (`install.rs`).
pub const CS2_GSI_PORT: u16 = 49124;
/// Largest body accepted (full game state is a few KiB).
pub const MAX_BODY: usize = 1024 * 1024;
/// The auth token CS2 must send; updated live when Settings changes it.
/// Empty: every post is ignored.
pub type SharedToken = Arc<RwLock<String>>;

pub fn shared(token: &str) -> SharedToken {
    Arc::new(RwLock::new(token.to_owned()))
}

/// Largest request head accepted.
pub const MAX_HEADER: usize = 16 * 1024;

const OK: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
const BAD: &[u8] = b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

#[derive(Debug)]
pub enum Parsed {
    Incomplete,
    /// `body` indexes into the buffer; `consumed` bytes make up this request.
    Request { body: Range<usize>, consumed: usize },
    Bad,
}

/// Parses the first request in `buf`.
pub fn parse_request(buf: &[u8]) -> Parsed {
    let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        return if buf.len() > MAX_HEADER { Parsed::Bad } else { Parsed::Incomplete };
    };
    if head_end > MAX_HEADER {
        return Parsed::Bad;
    }
    let Ok(head) = std::str::from_utf8(&buf[..head_end]) else { return Parsed::Bad };
    let len = head.split("\r\n").skip(1).find_map(|line| {
        let (k, v) = line.split_once(':')?;
        k.trim().eq_ignore_ascii_case("content-length").then(|| v.trim().parse::<usize>().ok())
    });
    let Some(Some(len)) = len else { return Parsed::Bad };
    if len > MAX_BODY {
        return Parsed::Bad;
    }
    let start = head_end + 4;
    if buf.len() < start + len {
        return Parsed::Incomplete;
    }
    Parsed::Request { body: start..start + len, consumed: start + len }
}

/// CS2 is sending: an accepted post (unix ms, 0: none) within the last 30 s.
/// CS2 posts at least every heartbeat (10 s in our cfg).
pub fn is_receiving(last_post_ms: u64, now: SystemTime) -> bool {
    let now_ms = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    last_post_ms != 0 && now_ms.saturating_sub(last_post_ms) <= 30_000
}

/// Listens on `127.0.0.1:port` (0: any free port).
pub async fn bind(port: u16) -> std::io::Result<TcpListener> {
    TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await
}

/// What the listener shares with the rest of the app (all live).
#[derive(Debug, Clone, Default)]
pub struct Cs2Link {
    pub token: SharedToken,
    /// Unix ms of the last accepted post (0: none).
    pub last_post: Arc<AtomicU64>,
    /// Why the port cannot be opened right now (retried until it can).
    pub bind_error: Arc<RwLock<Option<String>>>,
}

/// Pause between attempts to open a busy port.
const BIND_RETRY: std::time::Duration = std::time::Duration::from_secs(3);

/// Binds `port` (retrying while it is taken, e.g. by the previous listener
/// still closing) and serves until `cancel`.
pub async fn run_server(port: u16, link: Cs2Link, bus: Arc<EventBus>, cancel: CancellationToken) {
    run_server_with(port, link, bus, cancel, BIND_RETRY).await
}

pub async fn run_server_with(port: u16, link: Cs2Link, bus: Arc<EventBus>, cancel: CancellationToken, retry: std::time::Duration) {
    let listener = loop {
        match bind(port).await {
            Ok(l) => break l,
            Err(e) => {
                let msg = if e.kind() == std::io::ErrorKind::AddrInUse {
                    format!("Port {port} is in use by another program")
                } else {
                    format!("Cannot listen on port {port}: {e}")
                };
                let first = locks::read(&link.bind_error).is_none();
                if first {
                    tracing::warn!("cs2_gsi: {msg}; retrying every {} s", retry.as_secs_f32());
                }
                *locks::write(&link.bind_error) = Some(msg);
                tokio::select! {
                    _ = cancel.cancelled() => {
                        *locks::write(&link.bind_error) = None;
                        return;
                    }
                    _ = tokio::time::sleep(retry) => {}
                }
            }
        }
    };
    *locks::write(&link.bind_error) = None;
    tracing::info!("cs2_gsi: listening on 127.0.0.1:{port}");
    serve(listener, link.token, bus, cancel, link.last_post).await;
    tracing::info!("cs2_gsi: stopped");
}

pub async fn serve(listener: TcpListener, token: SharedToken, bus: Arc<EventBus>, cancel: CancellationToken, last_post: Arc<AtomicU64>) {
    let tracker = Arc::new(Mutex::new(Tracker::default()));
    loop {
        let stream = tokio::select! {
            _ = cancel.cancelled() => break,
            r = listener.accept() => r,
        };
        match stream {
            Ok((stream, _)) => {
                let conn = Conn { tracker: tracker.clone(), token: token.clone(), bus: bus.clone(), last_post: last_post.clone() };
                tokio::spawn(conn.run(stream, cancel.clone()));
            }
            Err(e) => {
                tracing::warn!("cs2_gsi: accept failed: {e}");
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
    }
}

struct Conn {
    tracker: Arc<Mutex<Tracker>>,
    token: SharedToken,
    bus: Arc<EventBus>,
    last_post: Arc<AtomicU64>,
}

impl Conn {
    async fn run(self, mut stream: TcpStream, cancel: CancellationToken) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let n = tokio::select! {
                _ = cancel.cancelled() => return,
                r = stream.read(&mut chunk) => r,
            };
            match n {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
            loop {
                match parse_request(&buf) {
                    Parsed::Incomplete => break,
                    Parsed::Bad => {
                        tracing::warn!("cs2_gsi: bad request, closing the connection");
                        let _ = stream.write_all(BAD).await;
                        return;
                    }
                    Parsed::Request { body, consumed } => {
                        self.handle(&buf[body]);
                        buf.drain(..consumed);
                        if stream.write_all(OK).await.is_err() {
                            return;
                        }
                    }
                }
            }
        }
    }

    fn handle(&self, body: &[u8]) {
        let Ok(v) = serde_json::from_slice::<Value>(body) else {
            tracing::warn!("cs2_gsi: body is not JSON");
            return;
        };
        let token = v.get("auth").and_then(|a| a.get("token")).and_then(Value::as_str);
        let expected = locks::read(&self.token).clone();
        if expected.is_empty() || token != Some(expected.as_str()) {
            tracing::debug!("cs2_gsi: post with a wrong token ignored");
            return;
        }
        let now = SystemTime::now();
        let ms = now.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        self.last_post.store(ms, Ordering::SeqCst);
        let events = locks::lock(&self.tracker).update(&v);
        for ev in events {
            match ev {
                Cs2Event::Kill { round_kills } => self.bus.push(BusEvent {
                    at: now,
                    kind: MarkerKind::Kill,
                    label: kill_label(round_kills),
                    trigger: Some(Trigger::Cs2Kill { round_kills }),
                }),
                Cs2Event::RoundWin => self.bus.push(BusEvent {
                    at: now,
                    kind: MarkerKind::RoundWin,
                    label: "Round win".into(),
                    trigger: Some(Trigger::Cs2RoundWin),
                }),
                Cs2Event::RoundEnd => {
                    self.bus.signal(Signal { at: now, trigger: Trigger::Cs2RoundEnd, label: "Round end".into() })
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::clips::MarkerKind;
    use std::time::{Duration, SystemTime};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn req(body: &str) -> Vec<u8> {
        format!("POST / HTTP/1.1\r\nHost: 127.0.0.1\r\ncontent-length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    #[test]
    fn parse_full_request() {
        let r = req("{\"a\":1}");
        match parse_request(&r) {
            Parsed::Request { body, consumed } => {
                assert_eq!(&r[body], b"{\"a\":1}");
                assert_eq!(consumed, r.len());
            }
            _ => panic!("expected a request"),
        }
    }

    #[test]
    fn parse_split_request() {
        let r = req("{\"a\":1}");
        let head_end = r.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        assert!(matches!(parse_request(&r[..10]), Parsed::Incomplete));
        assert!(matches!(parse_request(&r[..head_end]), Parsed::Incomplete));
        assert!(matches!(parse_request(&r[..r.len() - 1]), Parsed::Incomplete));
        assert!(matches!(parse_request(&r), Parsed::Request { .. }));
    }

    #[test]
    fn parse_two_pipelined() {
        let first = req("{}");
        let mut both = first.clone();
        both.extend(req("{\"b\":2}"));
        match parse_request(&both) {
            Parsed::Request { consumed, .. } => assert_eq!(consumed, first.len()),
            _ => panic!("expected a request"),
        }
    }

    #[test]
    fn parse_rejects_oversized() {
        let r = format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n", MAX_BODY + 1);
        assert!(matches!(parse_request(r.as_bytes()), Parsed::Bad));
    }

    #[test]
    fn parse_bad_header() {
        assert!(matches!(parse_request(b"POST / HTTP/1.1\r\nHost: x\r\n\r\n{}"), Parsed::Bad));
        assert!(matches!(parse_request(b"POST / HTTP/1.1\r\nContent-Length: abc\r\n\r\n"), Parsed::Bad));
        // Endless headers without an end are bad, not incomplete forever.
        let long = vec![b'a'; MAX_HEADER + 1];
        assert!(matches!(parse_request(&long), Parsed::Bad));
    }

    fn gsi(token: &str, round_kills: u8) -> String {
        serde_json::json!({
            "provider": { "steamid": "1" },
            "map": { "phase": "live", "round": 2 },
            "round": { "phase": "live" },
            "player": { "steamid": "1", "team": "CT", "state": { "round_kills": round_kills } },
            "auth": { "token": token }
        })
        .to_string()
    }

    async fn read_response(s: &mut tokio::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 256];
        while !buf.ends_with(b"\r\n\r\n") {
            let n = s.read(&mut chunk).await.unwrap();
            assert!(n > 0, "connection closed");
            buf.extend_from_slice(&chunk[..n]);
        }
        String::from_utf8(buf).unwrap()
    }

    #[tokio::test]
    async fn server_pushes_kill_marker() {
        let bus = Arc::new(EventBus::new(Duration::from_secs(60)));
        let listener = bind(0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback());
        let cancel = CancellationToken::new();
        let last_post = Arc::new(AtomicU64::new(0));
        tokio::spawn(serve(listener, shared("tok"), bus.clone(), cancel.clone(), last_post.clone()));

        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        for body in [gsi("tok", 0), gsi("tok", 1), gsi("wrong", 2)] {
            s.write_all(&req(&body)).await.unwrap();
            assert!(read_response(&mut s).await.starts_with("HTTP/1.1 200"));
        }
        let evs = bus.between(SystemTime::UNIX_EPOCH, SystemTime::now() + Duration::from_secs(1));
        assert_eq!(evs.len(), 1, "{evs:?}");
        assert_eq!(evs[0].kind, MarkerKind::Kill);
        assert_eq!(evs[0].label, "Kill");
        assert_eq!(evs[0].trigger, Some(crate::events::Trigger::Cs2Kill { round_kills: 1 }));
        assert!(last_post.load(Ordering::SeqCst) > 0);
        cancel.cancel();
    }

    #[tokio::test]
    async fn server_broadcasts_round_end_without_marker() {
        let bus = Arc::new(EventBus::new(Duration::from_secs(60)));
        let mut rx = bus.subscribe();
        let listener = bind(0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        tokio::spawn(serve(listener, shared("tok"), bus.clone(), cancel.clone(), Arc::new(AtomicU64::new(0))));
        let over = serde_json::json!({
            "provider": { "steamid": "1" },
            "map": { "phase": "live", "round": 2 },
            "round": { "phase": "over", "win_team": "CT" },
            "player": { "steamid": "1", "team": "CT", "state": { "round_kills": 0 } },
            "auth": { "token": "tok" }
        })
        .to_string();
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        for body in [gsi("tok", 0), over] {
            s.write_all(&req(&body)).await.unwrap();
            read_response(&mut s).await;
        }
        let evs = bus.between(SystemTime::UNIX_EPOCH, SystemTime::now() + Duration::from_secs(1));
        assert_eq!(evs.iter().map(|e| e.kind).collect::<Vec<_>>(), vec![MarkerKind::RoundWin]);
        let triggers: Vec<_> = std::iter::from_fn(|| rx.try_recv().ok()).map(|s| s.trigger).collect();
        assert_eq!(triggers, vec![crate::events::Trigger::Cs2RoundWin, crate::events::Trigger::Cs2RoundEnd]);
        cancel.cancel();
    }

    #[tokio::test]
    async fn bad_request_closes_connection() {
        let bus = Arc::new(EventBus::new(Duration::from_secs(60)));
        let listener = bind(0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        tokio::spawn(serve(listener, shared("tok"), bus, cancel.clone(), Arc::new(AtomicU64::new(0))));
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        s.write_all(b"POST / HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
        let mut buf = [0u8; 64];
        let n = tokio::time::timeout(Duration::from_secs(5), s.read(&mut buf)).await.unwrap().unwrap_or(0);
        assert!(n == 0 || String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 400"));
        cancel.cancel();
    }
}

#[cfg(test)]
mod receiving_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn receiving_means_a_post_within_30_s() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
        let ms = |s: u64| s * 1000;
        assert!(!is_receiving(0, now), "never posted");
        assert!(is_receiving(ms(990), now));
        assert!(is_receiving(ms(970), now));
        assert!(!is_receiving(ms(969), now));
    }
}

#[cfg(test)]
mod token_tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn kill_post(token: &str, k: u8) -> Vec<u8> {
        let body = serde_json::json!({
            "provider": { "steamid": "1" },
            "map": { "phase": "live", "round": 2 },
            "round": { "phase": "live" },
            "player": { "steamid": "1", "team": "CT", "state": { "round_kills": k } },
            "auth": { "token": token }
        })
        .to_string();
        format!("POST / HTTP/1.1\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }

    #[tokio::test]
    async fn server_picks_up_new_token() {
        let bus = Arc::new(EventBus::new(Duration::from_secs(60)));
        let token = shared("");
        let listener = bind(0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let cancel = CancellationToken::new();
        let last = Arc::new(AtomicU64::new(0));
        tokio::spawn(serve(listener, token.clone(), bus.clone(), cancel.clone(), last.clone()));
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        let mut buf = [0u8; 256];
        s.write_all(&kill_post("tok", 0)).await.unwrap();
        let _ = s.read(&mut buf).await.unwrap();
        assert_eq!(last.load(Ordering::SeqCst), 0, "empty token accepts nothing");
        *token.write().unwrap() = "tok".into();
        for k in [0, 1] {
            s.write_all(&kill_post("tok", k)).await.unwrap();
            let _ = s.read(&mut buf).await.unwrap();
        }
        assert!(last.load(Ordering::SeqCst) > 0);
        assert_eq!(bus.between(SystemTime::UNIX_EPOCH, SystemTime::now() + Duration::from_secs(1)).len(), 1);
        cancel.cancel();
    }
}

#[cfg(test)]
mod bind_tests {
    use super::*;
    use std::time::Duration;

    async fn wait_until(mut f: impl FnMut() -> bool) -> bool {
        for _ in 0..60 {
            if f() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn port_in_use_is_reported_and_retried() {
        let blocker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = blocker.local_addr().unwrap().port();
        let link = Cs2Link::default();
        let bus = Arc::new(EventBus::new(Duration::from_secs(60)));
        let cancel = CancellationToken::new();
        tokio::spawn(run_server_with(port, link.clone(), bus, cancel.clone(), Duration::from_millis(100)));
        assert!(wait_until(|| locks::read(&link.bind_error).is_some()).await, "bind failure not reported");
        let msg = locks::read(&link.bind_error).clone().unwrap();
        assert!(msg.contains(&port.to_string()), "{msg}");
        drop(blocker);
        assert!(wait_until(|| locks::read(&link.bind_error).is_none()).await, "never retried");
        assert!(tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok());
        cancel.cancel();
    }
}
