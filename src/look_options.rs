//! Look changes from the render audit (2026-12-14) that wait on the user's eye.
//!
//! Every switch starts at today's look. `BSG_LOOK=<name>[,<name>...]` in the environment turns
//! named switches on for one run (stills and clips for the decision); `BSG_LOOK=all` turns on
//! every one. Adopting a change is flipping its field in `LookOptions::TODAY`.

use std::sync::OnceLock;

/// The pending look switches; `false` everywhere is the game as it looks today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookOptions {
    /// G12: the boss's purple light and its bolts' orange lights only while the arena is dark,
    /// so a daylight fight stays on the engine's unlit image path.
    pub boss_light_only_in_dark: bool,
    /// G14: no faint gravity lens around the Magnetar and the Weaver's loom between pulls.
    pub no_idle_lens: bool,
}

impl LookOptions {
    /// The look the user has approved so far.
    pub const TODAY: Self = Self {
        boss_light_only_in_dark: false,
        no_idle_lens: false,
    };

    /// The switches in force: `TODAY`, with any named in `BSG_LOOK` turned on.
    pub fn current() -> Self {
        static CURRENT: OnceLock<LookOptions> = OnceLock::new();
        *CURRENT.get_or_init(|| match std::env::var("BSG_LOOK") {
            Ok(names) => Self::TODAY.with_names(&names),
            Err(_) => Self::TODAY,
        })
    }

    /// `self` with every switch named in the comma-separated `names` on.
    pub fn with_names(mut self, names: &str) -> Self {
        for name in names.split(',').map(str::trim) {
            let all = name == "all";
            self.boss_light_only_in_dark |= all || name == "boss_light";
            self.no_idle_lens |= all || name == "idle_lens";
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::LookOptions;

    #[test]
    fn named_switches_turn_on_alone_and_all_turns_on_every_one() {
        let lens = LookOptions::TODAY.with_names("idle_lens");
        assert!(lens.no_idle_lens && !lens.boss_light_only_in_dark);
        let all = LookOptions::TODAY.with_names("all");
        assert!(all.boss_light_only_in_dark && all.no_idle_lens);
        assert_eq!(LookOptions::TODAY.with_names(""), LookOptions::TODAY);
    }
}
