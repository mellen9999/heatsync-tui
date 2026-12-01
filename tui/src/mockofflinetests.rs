//! `--mock` is offline: `o` answers with a fixed list at once, and says nothing about the
//! network.

use super::*;
use std::time::Duration;

#[test]
fn the_picker_in_the_demo_answers_by_itself_with_a_fixed_list() {
    let mut a = crate::special::tests::app();
    a.feed = Feed::Mock(heatsync_core::mock::Driver::new());
    open_picker(&mut a);
    let f = a
        .pick_rx
        .recv_timeout(Duration::from_millis(200))
        .expect("answered at once, not after a network try");
    assert!(f.error.is_none(), "{:?}", f.error);
    assert!(
        f.entries.iter().any(|e| e.name == "mockstreamer"),
        "a fixed list"
    );
}
