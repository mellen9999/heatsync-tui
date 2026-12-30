//! a very busy merged twitch + kick tab, read through the core's public door: the kick leg's own clock
//! trails twitch's and its relay runs late, so its lines carry an older time than the twitch lines already
//! drawn. a live line lands at the bottom, in arrival order, whatever time its platform says: none of them
//! may land above the bottom.

use heatsync_core::{Channel, Extra, Message, Platform};

fn line(platform: Platform, n: usize, said_ms: u64) -> Message {
    Message {
        platform,
        user: format!("u{n}"),
        text: format!("m{n}"),
        color: None,
        badges: Vec::new(),
        reply_to: None,
        id: Some(format!("{platform:?}{n}")),
        gone: None,
        note: None,
        uid: None,
        extra: Extra {
            ts: said_ms / 1000,
            said_ms,
            ..Default::default()
        },
        emotes: None,
        tags: Vec::new(),
        heat: 0.0,
    }
}

#[test]
fn no_live_line_of_a_firehose_lands_above_the_bottom() {
    let mut c = Channel::new("x", Platform::Twitch, 500);
    c.extra = vec![(Platform::Kick, "x".into())];
    // 200 lines a second for 20s: twitch lands as it is said, kick 350ms behind its own stamp
    let t0 = 1_700_000_000_000u64;
    let mut arrivals: Vec<(u64, Platform, u64)> = (0..4000u64)
        .map(|i| {
            let said = t0 + i * 5;
            if i % 3 == 0 {
                (said + 350, Platform::Kick, said)
            } else {
                (said + 100, Platform::Twitch, said)
            }
        })
        .collect();
    arrivals.sort_by_key(|a| a.0);
    let (mut above, mut total) = (0, 0);
    for (n, (_, p, said)) in arrivals.into_iter().enumerate() {
        let id = line(p, n, said).id;
        c.record(line(p, n, said), 1);
        total += 1;
        if c.messages.back().and_then(|m| m.id.clone()) != id {
            above += 1;
        }
    }
    println!("lines above the bottom: {above} of {total}");
    assert_eq!(above, 0);
}
