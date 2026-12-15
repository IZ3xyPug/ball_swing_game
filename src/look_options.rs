//! Look changes from the render audit (2026-12-14) that wait on the user's eye.
//!
//! Every switch starts at today's look. `BSG_LOOK=<name>[,<name>...]` in the environment turns
//! named switches on for one run (stills and clips for the decision); `BSG_LOOK=all` turns on
//! every one. Adopting a change is flipping its field in `LookOptions::TODAY`.

use std::sync::OnceLock;

/// The pending look switches; `false` everywhere is the game as it looks today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LookOptions {
    /// G9: the bosses' particles that ride their source or stay where released drawn by GPU
    /// emitters instead of one game object each (`scenes/game/boss/gpu_fx.rs`).
    pub gpu_bursts: bool,
}

impl LookOptions {
    /// The look the user has approved so far.
    pub const TODAY: Self = Self {
        gpu_bursts: false,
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
            self.gpu_bursts |= all || name == "gpu_bursts";
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::LookOptions;

    #[test]
    fn named_switches_turn_on_alone_and_all_turns_on_every_one() {
        let all = LookOptions::TODAY.with_names("all");
        assert!(all.gpu_bursts);
        assert!(LookOptions::TODAY.with_names("gpu_bursts").gpu_bursts);
        assert_eq!(LookOptions::TODAY.with_names(""), LookOptions::TODAY);
    }
}
