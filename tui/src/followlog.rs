//! what `follow:colors` told this run: a channel login's colour, for a twitch name that no chat line has coloured
//! yet. memory only. (the went-live rows themselves are not kept here: they sit in chat, never in the mentions tab.)

use std::collections::HashMap;

#[derive(Default)]
pub struct FollowLog {
    /// channel login (lowercase) → `#rrggbb`, from `follow:colors`.
    colors: HashMap<String, String>,
}

impl FollowLog {
    /// fold in a colour map. true = something changed.
    pub fn set_colors(&mut self, colors: Vec<(String, String)>) -> bool {
        let mut changed = false;
        for (k, v) in colors {
            changed |= self.colors.insert(k, v.clone()) != Some(v);
        }
        changed
    }

    /// a twitch login's colour from the `follow:colors` map.
    pub fn login_color(&self, login: &str) -> Option<&str> {
        self.colors.get(&login.to_lowercase()).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_map_folds_in_and_answers_by_lowercase_login() {
        let mut l = FollowLog::default();
        assert_eq!(l.login_color("C_7"), None);
        assert!(l.set_colors(vec![("c_7".into(), "#ff0000".into())]));
        assert!(!l.set_colors(vec![("c_7".into(), "#ff0000".into())]));
        assert_eq!(l.login_color("C_7"), Some("#ff0000"));
    }
}
