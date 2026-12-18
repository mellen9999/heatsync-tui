//! the age step before adult emotes. the site and the extension refuse to turn an adult category on
//! until the account says it is 18 or older (and ask "are you 18 or older?" first); turning one off never
//! asks. this terminal keeps the four switches on the device, so the step is kept here: a yes is
//! remembered in its own file next to the config, never in the config itself, so a pasted or hand-edited
//! `show_nsfw=on`, a settings import and a copied config file cannot grant it.
//!
//! [`show`] is the one place the categories are put into force. the settings row, the config file read at
//! start and a settings import all end there; nothing else calls `cw::set_shown`.

use heatsync_core::cw;
use heatsync_core::i18n::{tr, trf};
use std::path::PathBuf;

const FILE: &str = "age";
const YES: &str = "18+";

fn path() -> Option<PathBuf> {
    crate::config::dir().map(|d| d.join(FILE))
}

/// this device has been told the person is 18 or older.
pub(crate) fn confirmed() -> bool {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_some_and(|t| t.trim() == YES)
}

/// remember the yes. a failure is told, and the categories stay off.
pub(crate) fn confirm() -> std::io::Result<()> {
    let p = path().ok_or_else(|| std::io::Error::other("no settings folder"))?;
    if let Some(d) = p.parent() {
        crate::config::make_dir(d)?;
    }
    crate::usagestore::write_atomic_keeping_mode(&p, &format!("{YES}\n"))
}

/// put the categories of `mask` into force; the bits held back (no yes on this device) are returned.
/// every category is an adult one, so with no yes nothing is shown. a smaller mask (a switch turned
/// off) never needs the yes.
pub(crate) fn show(mask: u8) -> u8 {
    let want = mask & cw::OPT_IN;
    let granted = if confirmed() { want } else { 0 };
    cw::set_shown(granted);
    want & !granted
}

/// the config keys of the categories in `mask`, as one phrase.
pub(crate) fn names(mask: u8) -> String {
    crate::config::CONTENT
        .iter()
        .filter(|c| c.1 & mask != 0)
        .map(|c| c.0)
        .collect::<Vec<_>>()
        .join(", ")
}

/// the plain line for categories a file or an import asked for that this device has not confirmed.
pub(crate) fn held_line(held: u8) -> String {
    trf("adult.held", &[("what", &names(held))])
}

/// the question, as the status line shows it.
pub(crate) fn ask_line() -> String {
    tr("adult.ask").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> PathBuf {
        crate::config::own_test_dir()
    }

    #[test]
    fn a_test_that_switches_a_category_on_never_reaches_another_tests_rows() {
        // every test runs on its own thread; one shared value let the yes test show flagged rows to the
        // inventory test running beside it (red on all three systems in ci, green here by timing)
        std::thread::spawn(|| cw::set_shown(cw::OPT_IN))
            .join()
            .unwrap();
        assert_eq!(cw::shown(), 0);
    }

    #[test]
    fn nothing_is_shown_until_this_device_has_a_yes() {
        let d = own();
        assert!(!confirmed());
        assert_eq!(show(cw::OPT_IN), cw::OPT_IN, "all four held back");
        assert_eq!(cw::shown(), 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_yes_lets_the_categories_through_and_is_kept_on_the_device() {
        let d = own();
        confirm().expect("saved");
        assert!(confirmed());
        assert_eq!(show(cw::SEXUAL | cw::HATE), 0);
        assert_eq!(cw::shown(), cw::SEXUAL | cw::HATE);
        assert_eq!(std::fs::read_to_string(d.join("age")).unwrap(), "18+\n");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn turning_off_never_needs_the_yes() {
        let d = own();
        cw::set_shown(cw::SEXUAL);
        assert_eq!(show(0), 0);
        assert_eq!(cw::shown(), 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn only_the_gates_own_file_with_its_own_word_counts() {
        let d = own();
        std::fs::write(d.join("age"), "yes\n").unwrap();
        assert!(!confirmed(), "any other word is no");
        std::fs::write(d.join("config"), "age=18+\nshow_nsfw=on\n").unwrap();
        assert!(!confirmed(), "the config file cannot grant it");
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_held_line_names_the_keys() {
        assert_eq!(names(cw::SEXUAL | cw::DRUGS), "show_nsfw, show_drugs");
    }
}
