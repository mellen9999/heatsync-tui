//! `/banreason`: the quick reasons a ban offers (the site's and the desktop's ban reasons). with any set,
//! a ban from a key always asks first and its line lists them by number: a digit bans with that reason
//! (`input/lineact.rs`). they are kept in the config file (`ban_reasons=`), on this machine.

use crate::app::App;
use crate::config::{reason_ok, MAX_REASONS};
use heatsync_core::i18n::{tr, trf};
use heatsync_core::slash::ReasonCmd;

pub(crate) fn run(app: &mut App, cmd: ReasonCmd) {
    let said = match cmd {
        ReasonCmd::List if app.ban_reasons.is_empty() => tr("banreason.none").into(),
        ReasonCmd::List => list(app),
        ReasonCmd::Add(r) => {
            let r = r.trim().to_string();
            if !reason_ok(&r) {
                tr("banreason.bad").into()
            } else if app.ban_reasons.contains(&r) {
                tr("banreason.have").into()
            } else if app.ban_reasons.len() >= MAX_REASONS {
                tr("banreason.full").into()
            } else {
                app.ban_reasons.push(r);
                crate::save_state(app);
                trf(
                    "banreason.added",
                    &[("n", &app.ban_reasons.len().to_string())],
                )
            }
        }
        ReasonCmd::Del(n) if n <= app.ban_reasons.len() => {
            app.ban_reasons.remove(n - 1);
            crate::save_state(app);
            tr("banreason.removed").into()
        }
        ReasonCmd::Del(_) => tr("banreason.no_such").into(),
    };
    app.status = Some(said);
}

/// `1 spam · 2 harassment`: the numbers a ban's question answers to.
pub(crate) fn list(app: &App) -> String {
    app.ban_reasons
        .iter()
        .enumerate()
        .map(|(i, r)| format!("{} {r}", i + 1))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::special::tests::app;

    #[test]
    fn reasons_are_added_once_listed_by_number_and_taken_out() {
        let mut a = app();
        run(&mut a, ReasonCmd::List);
        assert_eq!(a.status.as_deref(), Some(tr("banreason.none")));
        run(&mut a, ReasonCmd::Add("spam".into()));
        run(&mut a, ReasonCmd::Add(" hate speech ".into()));
        assert_eq!(a.status.as_deref(), Some("added ban reason 2"));
        run(&mut a, ReasonCmd::Add("spam".into()));
        assert_eq!(a.status.as_deref(), Some(tr("banreason.have")));
        run(&mut a, ReasonCmd::Add("a|b".into()));
        assert_eq!(a.status.as_deref(), Some(tr("banreason.bad")));
        run(&mut a, ReasonCmd::List);
        assert_eq!(a.status.as_deref(), Some("1 spam · 2 hate speech"));
        run(&mut a, ReasonCmd::Del(3));
        assert_eq!(a.status.as_deref(), Some(tr("banreason.no_such")));
        run(&mut a, ReasonCmd::Del(1));
        assert_eq!(a.ban_reasons, ["hate speech"]);
        for i in 0..20 {
            run(&mut a, ReasonCmd::Add(format!("r{i}")));
        }
        assert_eq!(a.ban_reasons.len(), MAX_REASONS);
        assert_eq!(a.status.as_deref(), Some(tr("banreason.full")));
    }

    #[test]
    fn the_file_keeps_nine_clean_reasons_in_order() {
        let cfg = crate::config::parse("ban_reasons=spam| spam |hate speech||a\u{7}b|x\n");
        assert_eq!(cfg.ban_reasons, ["spam", "hate speech", "x"]);
        let text = crate::config::render(&cfg);
        assert!(text.contains("ban_reasons=spam|hate speech|x\n"), "{text}");
        assert_eq!(crate::config::parse(&text).ban_reasons, cfg.ban_reasons);
        assert!(!crate::config::render(&crate::config::parse("")).contains("ban_reasons"));
    }
}
