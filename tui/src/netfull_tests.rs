//! fifty tabs: the restore joins are paced under the server's rate, and the rooms a full socket refuses are told.

use super::*;
use heatsync_core::tablegs::SOCKET_ROOMS;
use std::net::TcpListener;

fn kick(n: usize) -> Vec<Sub> {
    (0..n)
        .map(|i| (Platform::Kick, format!("room{i:02}")))
        .collect()
}

// the server takes 30 frames a second; a tab of three legs (twitch, kick, youtube) is four frames
// (twitch joins twice), so fifty of them are 200 frames, and the gap alone decides how fast they go
#[test]
fn fifty_tabs_of_three_legs_restore_far_under_the_servers_frame_rate() {
    let frames = 50 * 4;
    let per_second = 1000.0 / FRAME_GAP.as_millis() as f64;
    assert!(per_second <= 30.0, "{per_second} frames a second");
    let seconds = frames as f64 / per_second;
    assert!(seconds < 20.0, "the restore takes {seconds}s");
}

#[test]
fn restore_joins_go_out_one_per_gap_never_faster() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(s).unwrap();
        ws.get_mut()
            .set_read_timeout(Some(Duration::from_secs(4)))
            .unwrap();
        let mut at = Vec::new();
        while let Ok(WsMsg::Text(_)) = ws.read() {
            at.push(Instant::now());
        }
        at
    });
    // six tabs of three legs: 24 frames
    let mut subs: Vec<Sub> = Vec::new();
    for i in 0..6 {
        subs.push((Platform::Twitch, format!("t{i}")));
        subs.push((Platform::Kick, format!("k{i}")));
        subs.push((Platform::Youtube, format!("@y{i}")));
    }
    let (tx, _events) = mpsc::channel();
    let (_out_tx, out) = mpsc::channel();
    let (mut feed, mut carry) = (false, Carry::default());
    let end = session(
        &mut subs,
        &None,
        &mut feed,
        &tx,
        &out,
        &mut carry,
        (&url, Duration::from_millis(2600)),
    );
    assert!(matches!(end, SessionEnd::Dropped));
    let at = server.join().unwrap();
    assert_eq!(at.len(), 24);
    for w in at.windows(2) {
        let gap = w[1].duration_since(w[0]);
        assert!(gap >= Duration::from_millis(70), "two frames {gap:?} apart");
    }
}

#[test]
fn the_rooms_past_the_ceiling_are_the_refused_ones_and_each_is_told_once() {
    let mut told = Vec::new();
    assert!(refused_rooms(&kick(SOCKET_ROOMS), &mut told).is_empty());
    let subs = kick(SOCKET_ROOMS + 2);
    let fresh = refused_rooms(&subs, &mut told);
    assert_eq!(fresh, subs[SOCKET_ROOMS..].to_vec());
    assert!(refused_rooms(&subs, &mut told).is_empty(), "once each");
    // a room closed makes room: the next one in is no longer refused, and one pushed out again is told again
    let mut fewer = subs.clone();
    fewer.remove(0);
    assert!(refused_rooms(&fewer, &mut told).is_empty());
    assert_eq!(told, vec![fewer[SOCKET_ROOMS].clone()]);
    assert_eq!(
        refused_rooms(&subs, &mut told),
        vec![subs[SOCKET_ROOMS].clone()]
    );
}

#[test]
fn a_max_channels_error_frame_names_the_rooms_past_fifty_to_their_tabs() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (s, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(s).unwrap();
        ws.get_mut()
            .set_read_timeout(Some(Duration::from_millis(600)))
            .unwrap();
        for _ in 0..2 {
            ws.send(WsMsg::Text(
                r#"{"type":"error","message":"max channels reached"}"#.into(),
            ))
            .unwrap();
        }
        while ws.read().is_ok() {}
    });
    let mut subs = kick(SOCKET_ROOMS + 2);
    let (tx, events) = mpsc::channel();
    let (_out_tx, out) = mpsc::channel();
    let (mut feed, mut carry) = (false, Carry::default());
    let end = session(
        &mut subs,
        &None,
        &mut feed,
        &tx,
        &out,
        &mut carry,
        (&url, Duration::from_millis(400)),
    );
    assert!(matches!(end, SessionEnd::Dropped));
    server.join().unwrap();
    let told: Vec<_> = events
        .try_iter()
        .filter_map(|e| match e {
            ChatEvent::RoomFull(p, c) => Some((p, c)),
            _ => None,
        })
        .collect();
    assert_eq!(
        told,
        subs[SOCKET_ROOMS..].to_vec(),
        "two rooms, one line each"
    );
}
