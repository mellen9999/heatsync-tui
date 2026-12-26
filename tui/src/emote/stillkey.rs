//! the cache key of a video's still: its picture's address, a tag no address can hold, and the block it is
//! drawn in (`28x8` cells). the block is in the key because it is decided by the layout BEFORE the picture
//! loads (the rows are reserved up front, nothing moves when it lands), so the picture is built to exactly
//! that block, on every tier, and a different block (the pane was resized) is its own picture.

const STILL_TAG: &str = "\n\u{1}still";

/// the key of the picture at `url` drawn `cols` x `rows` cells.
pub(crate) fn still_key(url: &str, cols: u16, rows: u16) -> String {
    format!("{url}{STILL_TAG}{cols}x{rows}")
}

/// a still's picture address and its block, or `None` for any other key (or a block that is not two
/// whole numbers of 1 or more).
pub(crate) fn split_still(key: &str) -> Option<(&str, u16, u16)> {
    let key = super::render::split_under(key).0;
    let (url, block) = key.rsplit_once(STILL_TAG)?;
    let (cols, rows) = block.split_once('x')?;
    let (cols, rows) = (cols.parse::<u16>().ok()?, rows.parse::<u16>().ok()?);
    (cols > 0 && rows > 0 && !url.is_empty()).then_some((url, cols, rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_holds_its_address_and_its_block() {
        let k = still_key("https://x.test/a.jpg?u=1", 28, 8);
        assert_eq!(split_still(&k), Some(("https://x.test/a.jpg?u=1", 28, 8)));
        assert_ne!(
            k,
            still_key("https://x.test/a.jpg?u=1", 27, 8),
            "another block, another picture"
        );
    }

    #[test]
    fn nothing_else_is_a_still() {
        for k in [
            "https://x.test/a.png",
            "https://x.test/a.png\n\u{1}badge",
            "https://x.test/a.png\n\u{1}big",
            "\n\u{1}still28x8",
            "https://x.test/a.png\n\u{1}still",
            "https://x.test/a.png\n\u{1}still28",
            "https://x.test/a.png\n\u{1}still0x8",
            "https://x.test/a.png\n\u{1}still28x0",
            "https://x.test/a.png\n\u{1}stillaxb",
            "https://x.test/a.png\n\u{1}still99999x8",
        ] {
            assert_eq!(split_still(k), None, "{k:?}");
        }
    }
}
