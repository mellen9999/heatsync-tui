//! what a long-lived websocket here needs and `tungstenite::connect` does not give: a dial that gives up
//! (name lookup to the end of the handshake, bounded), writes that fail instead of stalling on a dead line,
//! and a wait between tries that forgets a session that was good.

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;

pub(crate) type Socket = tungstenite::WebSocket<MaybeTlsStream<TcpStream>>;

/// the longest one dial may take, from the name lookup to the end of the handshake.
pub(crate) const DIAL: Duration = Duration::from_secs(15);
/// how long a write may stall before the line is called dead.
const WRITE: Duration = Duration::from_secs(10);

/// the socket under the tls layer, to set its read timeout.
pub(crate) fn tcp_of(ws: &mut Socket) -> Option<&TcpStream> {
    match ws.get_mut() {
        MaybeTlsStream::Plain(s) => Some(s),
        MaybeTlsStream::Rustls(s) => Some(s.get_ref()),
        _ => None,
    }
}

/// open `url` within `limit`, or give up. the work runs on its own thread so a name lookup that never
/// answers cannot hold the caller: the thread ends on its own when the system gives up on the lookup.
pub(crate) fn dial(url: &str, cfg: Option<WebSocketConfig>, limit: Duration) -> Result<Socket, ()> {
    let url = url.to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(open(&url, cfg, limit));
    });
    rx.recv_timeout(limit).map_err(|_| ())?
}

fn open(url: &str, cfg: Option<WebSocketConfig>, limit: Duration) -> Result<Socket, ()> {
    let began = Instant::now();
    let left = || limit.checked_sub(began.elapsed()).filter(|d| !d.is_zero());
    let parsed = url::Url::parse(url).map_err(|_| ())?;
    let host = parsed.host_str().ok_or(())?;
    let port = parsed.port_or_known_default().ok_or(())?;
    let mut stream = None;
    for addr in (host, port).to_socket_addrs().map_err(|_| ())? {
        let Some(t) = left() else { break };
        if let Ok(s) = TcpStream::connect_timeout(&addr, t) {
            stream = Some(s);
            break;
        }
    }
    let stream = stream.ok_or(())?;
    // the handshake is held to what is left of the limit, reads and writes alike
    let t = left().ok_or(())?;
    stream.set_read_timeout(Some(t)).map_err(|_| ())?;
    stream.set_write_timeout(Some(t)).map_err(|_| ())?;
    let (mut ws, _) =
        tungstenite::client_tls_with_config(url, stream, cfg, None).map_err(|_| ())?;
    if let Some(s) = tcp_of(&mut ws) {
        let _ = s.set_write_timeout(Some(WRITE));
    }
    Ok(ws)
}

/// the wait between reconnects: doubles up to `max`, and starts over after a session that lasted.
pub(crate) struct Backoff {
    cur: Duration,
    max: Duration,
}

/// a session that lived this long was a good one: the next drop starts from the short wait again.
const HEALTHY: Duration = Duration::from_secs(30);
const START: Duration = Duration::from_secs(1);

impl Backoff {
    pub(crate) fn new(max: Duration) -> Backoff {
        Backoff { cur: START, max }
    }

    /// how long to wait now, after a session that `lived` this long; the next wait is longer.
    pub(crate) fn wait(&mut self, lived: Duration) -> Duration {
        if lived >= HEALTHY {
            self.cur = START;
        }
        let now = self.cur;
        self.cur = (self.cur * 2).min(self.max);
        now
    }
}

/// how much longer the wall clock may run than the monotonic one between two looks before it was a sleep.
const SLEPT: i64 = 15_000;

/// a laptop that slept. the monotonic clock (`Instant`) stops while the machine is suspended (linux, mac), so
/// every quiet timer here reads the whole night as a few seconds and goes on trusting a line the server
/// dropped hours ago. the wall clock does not stop: a loop pass that took far longer by it than by the
/// monotonic one slept in the middle. the caller drops the socket and dials again, which asks the room
/// for what it said meanwhile.
pub(crate) struct Wake {
    mono: Instant,
    wall: i64,
}

impl Wake {
    pub(crate) fn new() -> Wake {
        Wake {
            mono: Instant::now(),
            wall: crate::clock::now_ms(),
        }
    }

    /// true when the machine slept since the last look.
    pub(crate) fn slept(&mut self) -> bool {
        self.slept_at(Instant::now(), crate::clock::now_ms())
    }

    fn slept_at(&mut self, mono: Instant, wall: i64) -> bool {
        let ran = i64::try_from(mono.saturating_duration_since(self.mono).as_millis()).unwrap_or(0);
        let passed = wall.saturating_sub(self.wall);
        (self.mono, self.wall) = (mono, wall);
        passed.saturating_sub(ran) > SLEPT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_night_asleep_is_told_from_a_quiet_one() {
        let t0 = Instant::now();
        let mut w = Wake {
            mono: t0,
            wall: 1_000_000,
        };
        // an ordinary pass, and a stalled one (both clocks ran the same minute): no sleep
        assert!(!w.slept_at(t0 + secs(1), 1_001_000));
        assert!(!w.slept_at(t0 + secs(61), 1_061_000));
        // the lid shut for eight hours: the monotonic clock moved a second, the wall clock a night
        assert!(w.slept_at(t0 + secs(62), 1_061_000 + 8 * 3_600_000));
        // and the pass after it is ordinary again
        assert!(!w.slept_at(t0 + secs(63), 1_061_000 + 8 * 3_600_000 + 1_000));
        // a nap of 20 seconds is one too; a clock set back or a few seconds of drift is not
        assert!(w.slept_at(t0 + secs(64), 1_061_000 + 8 * 3_600_000 + 2_000 + 20_000));
        assert!(!w.slept_at(t0 + secs(65), 0));
        assert!(!w.slept_at(t0 + secs(70), 5_000 + 9_000));
    }

    #[test]
    fn the_wait_doubles_to_its_cap_and_stays_there_while_sessions_are_short() {
        let mut b = Backoff::new(secs(15));
        let waits: Vec<_> = (0..7).map(|_| b.wait(secs(2))).collect();
        assert_eq!(waits, [1, 2, 4, 8, 15, 15, 15].map(secs));
    }

    #[test]
    fn a_session_that_lasted_starts_the_wait_over() {
        let mut b = Backoff::new(secs(15));
        for _ in 0..6 {
            b.wait(secs(1));
        }
        assert_eq!(
            b.wait(secs(29)),
            secs(15),
            "a near miss is still a short session"
        );
        assert_eq!(
            b.wait(secs(30)),
            secs(1),
            "a good session forgets the climb"
        );
        assert_eq!(b.wait(secs(1)), secs(2), "and the climb begins again");
    }

    #[test]
    fn a_server_that_takes_the_call_and_never_answers_is_given_up_on() {
        // the listener is open (the kernel takes the connection) but nothing ever reads or answers it
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", l.local_addr().unwrap());
        let t = Instant::now();
        assert!(dial(&url, None, Duration::from_millis(400)).is_err());
        assert!(t.elapsed() < secs(3), "gave up by the limit, not by luck");
    }

    #[test]
    fn a_closed_port_is_refused_at_once() {
        // port 1 (tcpmux) is closed on every machine this runs on. a port bound and dropped is handed
        // out again, and a test beside this one can be listening on it by the time the call goes out
        let url = "ws://127.0.0.1:1/";
        let t = Instant::now();
        assert!(dial(url, None, secs(5)).is_err());
        assert!(t.elapsed() < secs(3));
    }

    #[test]
    fn a_server_that_answers_is_dialled() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let _ws = tungstenite::accept(s).unwrap();
            std::thread::sleep(Duration::from_millis(300));
        });
        let mut ws = dial(&url, None, secs(5)).expect("the handshake lands");
        assert!(tcp_of(&mut ws).is_some());
        h.join().unwrap();
    }

    #[test]
    fn not_a_url_is_no_dial() {
        assert!(dial("not a url", None, secs(1)).is_err());
        assert!(dial("ws:///nohost", None, secs(1)).is_err());
    }
}
