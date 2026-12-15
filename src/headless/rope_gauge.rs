//! `HEADLESS_ROPE_GAUGE=1`: how far the drawn rope misses the drawn ball and node.
//!
//! Read after each tick, where the frame draws: the ball and the node as the physics step left
//! them, and the rope's quad as the game laid it. The ball's and the node's centres should sit
//! on the rope's axis (offset 0), and the ball end should stop the style's pad past the ball
//! (`ROPE_PLAYER_PAD`, 93 px, for the classic rope; 0 for a premium strip). Printed as `rope-gauge:` lines.
//!
//! `HEADLESS_CATCHUP=<every>:<ticks>`: every `every` frames, one slow frame that catches up
//! with `ticks` ticks before it is drawn (a `FrameTicksEvent`, then the ticks), as the platform
//! sends after a lag frame. The gauge reads the drawn (last) tick.

use quartz::{Canvas, Value};

/// Running worst and mean of the rope's misses.
#[derive(Default)]
pub(super) struct RopeGauge {
    samples: u32,
    ball_worst: f32,
    ball_sum: f32,
    hook_worst: f32,
    hook_sum: f32,
    pad_worst: f32,
}

/// The slow frames to stage: every `every` frames, `ticks` ticks in one.
#[derive(Clone, Copy)]
pub(super) struct CatchUp {
    pub every: u64,
    pub ticks: u32,
}

impl CatchUp {
    pub(super) fn from_env() -> Option<Self> {
        let spec = std::env::var("HEADLESS_CATCHUP").ok()?;
        let (every, ticks) = spec.split_once(':')?;
        Some(Self { every: every.parse::<u64>().ok()?.max(1), ticks: ticks.parse::<u32>().ok()?.max(2) })
    }

    /// The extra ticks to run before frame `frame`'s own (0 on an ordinary frame).
    pub(super) fn extra_ticks(self, frame: u64) -> u32 {
        if frame > 0 && frame % self.every == 0 { self.ticks - 1 } else { 0 }
    }
}

impl RopeGauge {
    pub(super) fn from_env() -> Option<Self> {
        std::env::var("HEADLESS_ROPE_GAUGE").is_ok().then(Self::default)
    }

    /// Where the rope is drawn against the ball and its node this frame, when it is drawn: a
    /// line to print when it misses either by more than 2 px.
    pub(super) fn sample(&mut self, canvas: &Canvas, frame: u64) -> Option<String> {
        let anchor = Self::hook_centre(canvas)?;
        let rope = canvas.get_game_object("rope").filter(|rope| rope.visible)?;
        let ball = canvas.get_game_object("player").map(|p| (p.position.0 + p.size.0 * 0.5, p.position.1 + p.size.1 * 0.5))?;
        let centre = (rope.position.0 + rope.size.0 * 0.5, rope.position.1 + rope.size.1 * 0.5);
        let (sin, cos) = rope.rotation.to_radians().sin_cos();
        let axis = (-sin, cos);
        let across = |p: (f32, f32)| ((p.0 - centre.0) * axis.1 - (p.1 - centre.1) * axis.0).abs();
        let along = |p: (f32, f32)| (p.0 - centre.0) * axis.0 + (p.1 - centre.1) * axis.1;
        let (ball_off, hook_off) = (across(ball), across(anchor));
        let pad = rope.size.1 * 0.5 - along(ball).abs();
        let classic = !matches!(canvas.get_var("player_rope_style_selected"), Some(Value::I32(style)) if style > 0);
        let pad_miss = (pad - if classic { crate::scenes::game::physics::ROPE_PLAYER_PAD } else { 0.0 }).abs();
        self.samples += 1;
        self.ball_sum += ball_off;
        self.hook_sum += hook_off;
        self.ball_worst = self.ball_worst.max(ball_off);
        self.hook_worst = self.hook_worst.max(hook_off);
        self.pad_worst = self.pad_worst.max(pad_miss);
        (ball_off > 2.0 || hook_off > 2.0 || pad_miss > 2.0).then(|| {
            format!("rope-gauge: frame {frame} ball off axis {ball_off:.1} px, node off axis {hook_off:.1} px, ball-end pad miss {pad_miss:.1} px")
        })
    }

    #[expect(clippy::cast_precision_loss, reason = "a run's frame count stays far below 2^24")]
    pub(super) fn report(&self) -> String {
        let mean = |sum: f32| if self.samples == 0 { 0.0 } else { sum / self.samples as f32 };
        format!("rope-gauge: {} drawn frames; ball off axis worst {:.1} mean {:.2} px; node off axis worst {:.1} mean {:.2} px; ball-end pad miss worst {:.1} px",
            self.samples, self.ball_worst, mean(self.ball_sum), self.hook_worst, mean(self.hook_sum), self.pad_worst)
    }

    /// The tethered node's drawn centre, or the anchor point when no node is named.
    fn hook_centre(canvas: &Canvas) -> Option<(f32, f32)> {
        let run = crate::scenes::game::build_scene::run_state().lock().ok()?.as_ref().cloned()?;
        let state = run.lock().ok()?;
        if !state.hooked { return None; }
        let fallback = (state.hook_x, state.hook_y);
        let node = canvas.get_game_object(&state.active_hook).map(|n| (n.position.0 + n.size.0 * 0.5, n.position.1 + n.size.1 * 0.5));
        Some(node.unwrap_or(fallback))
    }
}
