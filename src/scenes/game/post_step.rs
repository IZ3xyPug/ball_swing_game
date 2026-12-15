//! What the frame draws at the cat, laid where the physics step left it.
//!
//! The game's tick callbacks run before the crystalline step, which then moves the cat by its
//! momentum in equal substeps, with collisions, and the terrain plugin pushes it out of pads
//! after that. Anything placed in the tick from `State` (or from the cat's object then) is a
//! step behind the drawn ball, more on a catch-up frame's ticks and none at all in hitstop. This
//! plugin runs after the step instead: `on_post_solve` moves the MYSTIC strands' guides before
//! the engine spawns this frame's particles from them, and `on_post_update` (after the terrain
//! push-out) lays the rope, the air shield and the magnet debug ring. Whatever is placed from the
//! camera waits for `on_post_camera`, after the camera's move: read before it, the camera is a
//! step old (and without this frame's shake and zoom punch), so a mark trails what it marks.

use std::any::Any;
use std::sync::{Arc, Mutex};

use quartz::{Canvas, Effect, EffectColor, Image, QuartzPlugin, ShapeType, Value};

use crate::constants::{
    AIRSHIELD_AHEAD_OFFSET, AIRSHIELD_SPEED_THRESHOLD, COIN_MAGNET_RADIUS, HOOK_R, ROPE_LEN_MAX, ROPE_LEN_MIN,
    ROPE_THICKNESS,
};
use crate::shop::SHOP_ROPE_COLORS;
use crate::state::State;

use super::physics;

/// The cat's centre and momentum as the step left them.
#[derive(Clone, Copy)]
struct Ball {
    centre: (f32, f32),
    momentum: (f32, f32),
}

/// The rope's straight run from its node to the ball, and the tick that picks its frame.
#[derive(Clone, Copy)]
struct RopeRun {
    node: (f32, f32),
    ball: (f32, f32),
    tick: u64,
}

/// The game's post-step placer (one per canvas; `install` replaces it on every run).
pub(crate) struct PostStep {
    /// Where the ball ended the last step: the air shield faces the motion between the two.
    last_centre: Option<(f32, f32)>,
}

impl PostStep {
    const NAME: &'static str = "bsg_post_step";

    /// Put a fresh placer on the canvas (a run's start or a respawn).
    pub(crate) fn install(canvas: &mut Canvas) {
        canvas.remove_plugin(Self::NAME);
        canvas.add_plugin(Self { last_centre: None });
    }

    fn run() -> Option<Arc<Mutex<State>>> {
        super::build_scene::run_state().lock().ok()?.as_ref().cloned()
    }

    fn ball(canvas: &Canvas) -> Option<Ball> {
        let body = canvas.get_game_object("player")?;
        let centre = (body.position.0 + body.size.0 * 0.5, body.position.1 + body.size.1 * 0.5);
        Some(Ball { centre, momentum: body.momentum })
    }

    /// The node end and the ball end, when the rope is drawn this frame.
    fn rope_run(canvas: &Canvas, ball: Ball) -> Option<RopeRun> {
        if !canvas.get_game_object("rope").is_some_and(|rope| rope.visible) {
            return None;
        }
        let run = Self::run()?;
        let state = run.lock().ok()?;
        if !state.hooked || state.god_mode {
            return None;
        }
        let node = canvas.get_game_object(&state.active_hook)
            .map_or((state.hook_x, state.hook_y), |n| (n.position.0 + n.size.0 * 0.5, n.position.1 + n.size.1 * 0.5));
        Some(RopeRun { node, ball: ball.centre, tick: u64::from(state.ticks) })
    }

    fn place_rope(canvas: &mut Canvas, ball: Ball) {
        let Some(run) = Self::rope_run(canvas, ball) else { return };
        let colour_idx = match canvas.get_var("player_rope_selected") {
            Some(Value::I32(v)) => usize::try_from(v).unwrap_or(0),
            _ => 0,
        }
        .min(SHOP_ROPE_COLORS.len() - 1);
        let style_idx = match canvas.get_var("player_rope_style_selected") {
            Some(Value::I32(v)) => usize::try_from(v).unwrap_or(0),
            _ => 0,
        }
        .min(crate::cosmetics::ROPE_STYLES.len() - 1);
        if style_idx == 0 {
            Self::lay_classic_rope(canvas, run, colour_idx);
        } else {
            Self::lay_styled_rope(canvas, run, (style_idx, colour_idx));
        }
    }

    /// The classic energy rope: its own GIF, stretched past both ends, where it fades out (under
    /// the node, and under the ball).
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "rope lengths are a few thousand px at most")]
    fn lay_classic_rope(canvas: &mut Canvas, run: RopeRun, colour_idx: usize) {
        let (unit, dist) = Self::direction(run.node, run.ball);
        let reach = ((dist - ROPE_LEN_MIN) / (ROPE_LEN_MAX - ROPE_LEN_MIN).max(1.0)).clamp(0.0, 1.0);
        let hook_pad = physics::ROPE_HOOK_PAD + physics::ROPE_HOOK_PAD_MAX_BONUS * reach;
        let start = (run.node.0 - unit.0 * hook_pad, run.node.1 - unit.1 * hook_pad);
        let end = (run.ball.0 + unit.0 * physics::ROPE_PLAYER_PAD, run.ball.1 + unit.1 * physics::ROPE_PLAYER_PAD);
        let length = Self::direction(start, end).1;
        let beam = ROPE_THICKNESS.max(2.0);
        let frame_idx = (run.tick as usize / 2) % physics::rope_fx_frames().len().max(1);
        let rgb = SHOP_ROPE_COLORS[colour_idx];
        let picture = physics::rope_fx_image(frame_idx, length.round().max(1.0) as u32, beam.round().max(2.0) as u32, colour_idx as u8, rgb);
        canvas.clear_effect("rope");
        Self::lay_quad(canvas, (start, end), (beam, length), picture);
    }

    /// A premium style: its tile repeated along the rope by the effect, from the node's rim to the
    /// ball's centre (the ball draws over that end). The phase is anchored at the node end, so the
    /// pattern stays on the node while the drawn length breathes.
    fn lay_styled_rope(canvas: &mut Canvas, run: RopeRun, (style_idx, colour_idx): (usize, usize)) {
        let style = &crate::cosmetics::ROPE_STYLES[style_idx];
        let unit = Self::direction(run.node, run.ball).0;
        let start = (run.node.0 + unit.0 * HOOK_R * 0.85, run.node.1 + unit.1 * HOOK_R * 0.85);
        let length = Self::direction(start, run.ball).1;
        #[expect(clippy::cast_precision_loss, reason = "the tick count stays far below 2^24 in a run")]
        let t = run.tick as f32 / 60.0;
        let rgb = crate::cosmetics::rope_tint(style_idx, colour_idx, SHOP_ROPE_COLORS[colour_idx]);
        let Some(tile) = crate::cosmetics::rope_tile(style_idx, crate::cosmetics::rope_frame(style, t), rgb) else { return };
        // Widened with the pattern's length, so no style reads thinner than the classic rope.
        let scale = crate::cosmetics::rope_beam_scale(style_idx);
        let beam = style.beam * scale;
        let repeats = length / (style.cell_len() * scale).max(1.0);
        Self::lay_quad(canvas, (start, run.ball), (beam, length), physics::transparent_pixel());
        canvas.attach_effect(
            "rope",
            Effect::TiledStrip { image: tile, repeats, phase: t * style.flow - repeats, mirror: style.mirror, alpha: 1.0 },
            EffectColor::WHITE,
            (beam, length),
        );
    }

    /// The rope's quad from `start` to `end`: its local y runs from the ball end (0) to the node.
    fn lay_quad(canvas: &mut Canvas, (start, end): ((f32, f32), (f32, f32)), size: (f32, f32), picture: Arc<image::RgbaImage>) {
        let middle = ((start.0 + end.0) * 0.5, (start.1 + end.1) * 0.5);
        let angle = (end.1 - start.1).atan2(end.0 - start.0).to_degrees();
        let Some(rope) = canvas.get_game_object_mut("rope") else { return };
        rope.size = size;
        rope.position = (middle.0 - size.0 * 0.5, middle.1 - size.1 * 0.5);
        rope.rotation = angle + 90.0;
        rope.visible = true;
        rope.set_image(Image { recolor: None, shape: ShapeType::Rectangle(0.0, size, 0.0), image: picture, color: None });
    }

    /// The unit vector from `from` to `to`, and the distance (at least 1).
    fn direction(from: (f32, f32), to: (f32, f32)) -> ((f32, f32), f32) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let dist = dx.hypot(dy).max(1.0);
        ((dx / dist, dy / dist), dist)
    }

    /// The air shield, ahead of the ball along its motion over the last step.
    fn place_airshield(&mut self, canvas: &mut Canvas, ball: Ball) {
        let last = self.last_centre.replace(ball.centre);
        let speed = ball.momentum.0.hypot(ball.momentum.1);
        let Some(shield) = canvas.get_game_object_mut("airshield") else { return };
        if speed < AIRSHIELD_SPEED_THRESHOLD {
            shield.visible = false;
            return;
        }
        let motion = last.map_or(ball.momentum, |(x, y)| (ball.centre.0 - x, ball.centre.1 - y));
        let motion_len = motion.0.hypot(motion.1);
        let (dx, dy) = if motion_len > 0.001 {
            (motion.0 / motion_len, motion.1 / motion_len)
        } else {
            (ball.momentum.0 / speed, ball.momentum.1 / speed)
        };
        // Anchored by its right-middle point, turned so that point leads the motion.
        let ahead = crate::constants::PLAYER_R + AIRSHIELD_AHEAD_OFFSET;
        let middle = (ball.centre.0 + dx * (ahead - shield.size.0 * 0.5), ball.centre.1 + dy * (ahead - shield.size.0 * 0.5));
        shield.position = (middle.0 - shield.size.0 * 0.5, middle.1 - shield.size.1 * 0.5);
        shield.rotation = dy.atan2(dx).to_degrees();
        shield.visible = true;
    }

    fn place_magnet_ring(canvas: &mut Canvas, ball: Ball) {
        let shown = Self::run().and_then(|run| run.lock().ok().map(|state| state.magnet_debug)).unwrap_or(false);
        if let Some(ring) = canvas.get_game_object_mut("coin_magnet_radius") {
            ring.position = (ball.centre.0 - COIN_MAGNET_RADIUS, ball.centre.1 - COIN_MAGNET_RADIUS);
            ring.visible = shown;
        }
    }

    /// Everything held on screen or sized in screen px: the boss and generator edge arrows, the
    /// comet warnings, the second-wind pop, the hangar's back layer, Omni's aim line, and the
    /// warp overlay on the ball. Also run by the headless mark gauge. (`on_post_camera`), callable again by the headless mark gauge.
    pub(crate) fn place_from_camera(canvas: &mut Canvas) {
        if !canvas.is_scene("game") { return; }
        if let Some(run) = Self::run() {
            super::boss::place_boss_indicators(canvas, &run);
            super::collision::place_comet_warnings(canvas, &run);
        }
        super::second_wind_pop::place_after_camera(canvas);
        super::hangar::place_after_camera(canvas);
        let Some(ball) = Self::ball(canvas) else { return };
        Self::centre_warp(canvas, ball);
        super::abilities::AbilityTouch::place_aim(canvas, ball.centre);
    }

    /// The warp overlay, while shown, centred on the ball so its speed lines or wormhole meet
    /// where the ball is drawn (its size is set by each warp).
    fn centre_warp(canvas: &mut Canvas, ball: Ball) {
        let Some(warp) = canvas.get_game_object_mut("warp_flash").filter(|warp| warp.visible) else { return };
        warp.position = (ball.centre.0 - warp.size.0 * 0.5, ball.centre.1 - warp.size.1 * 0.5);
    }

    /// The MYSTIC strands' guides, weaving round the ball before its particles spawn.
    fn weave_mystic(canvas: &mut Canvas, ball: Ball) {
        if !matches!(canvas.get_var(super::mystic_trail::VAR), Some(Value::Bool(true))) {
            return;
        }
        let t = canvas.get_i32("mystic_trail_t") + 1;
        canvas.set_var("mystic_trail_t", t);
        super::mystic_trail::weave(canvas, super::mystic_trail::GUIDES, t, ball.centre, ball.momentum);
    }
}

impl QuartzPlugin for PostStep {
    fn as_any(&self) -> &dyn Any { self }
    fn as_any_mut(&mut self) -> &mut dyn Any { self }
    fn name(&self) -> &str { Self::NAME }

    fn on_post_solve(&mut self, canvas: &mut Canvas, _dt: f32) {
        if !canvas.is_scene("game") { return; }
        if let Some(ball) = Self::ball(canvas) {
            Self::weave_mystic(canvas, ball);
        }
    }

    fn on_post_update(&mut self, canvas: &mut Canvas, _dt: f32) {
        if !canvas.is_scene("game") { return; }
        let Some(ball) = Self::ball(canvas) else { return };
        Self::place_rope(canvas, ball);
        self.place_airshield(canvas, ball);
        Self::place_magnet_ring(canvas, ball);
    }

    fn on_post_camera(&mut self, canvas: &mut Canvas) {
        Self::place_from_camera(canvas);
    }
}
