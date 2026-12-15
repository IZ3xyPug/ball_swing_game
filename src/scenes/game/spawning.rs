use quartz::*;
use quartz::plugin::terrain_collision::TerrainCollisionCall;
use std::sync::{Arc, Mutex, OnceLock};

use crate::constants::*;
use crate::gameplay::*;
use crate::hazards::{self, Hazard, Support};
use crate::images::*;
use crate::state::*;
use crate::level_gen::{clamp_into_envelope, hop_is_reachable, max_reachable_x};
use super::helpers::*;

static GWELLON_TEMPLATE: OnceLock<AnimatedSprite> = OnceLock::new();
static COMET_TEMPLATE: OnceLock<AnimatedSprite> = OnceLock::new();

pub fn comet_template() -> AnimatedSprite {
    COMET_TEMPLATE.get_or_init(|| CometAssets::sprite_now().expect("comet.gif decode")).clone()
}

fn gwellon_template() -> AnimatedSprite {
    GWELLON_TEMPLATE.get_or_init(|| {
        AnimatedSprite::new(include_bytes!("../../../assets/gwellon.gif"), (256.0, 256.0), GWELL_FPS)
            .expect("gwellon.gif decode")
    }).clone()
}

/// Returns animation duration in ticks, scaled down at higher player speeds.
/// Base: SPAWN_ANIM_TICKS at normal pace. Halves at `cap` (the player's max
/// momentum — which buffs/upgrades can raise above MOMENTUM_CAP).
#[inline]
fn spawn_anim_ticks_for_speed(vx: f32, cap: f32) -> u32 {
    let speed_t = (vx.abs() / cap.max(1.0)).min(1.0);
    // Lerp from SPAWN_ANIM_TICKS down to SPAWN_ANIM_TICKS/2 as speed goes 0→cap.
    let ticks = SPAWN_ANIM_TICKS as f32 * (1.0 - speed_t * 0.5);
    (ticks as u32).max(10)
}

fn ensure_pad_dynamic_outline(c: &mut Canvas, id: &str) {
    use crate::images::pad_gif_frame0_cached;
    let frame0 = pad_gif_frame0_cached();
    if frame0.width() == 0 || frame0.height() == 0 {
        return;
    }
    c.run(Action::PluginCall {
        name: "terrain_collision".into(),
        payload: Arc::new(TerrainCollisionCall::PinCollisionImage {
            name: id.to_string(),
            image: frame0,
            object_size: (PAD_W, PAD_H),
            threshold: 10,
            rdp_epsilon: 2.0,
        }),
    });
}

/// Advance all active spawn-build animations by one tick.
/// Must be called once per frame, before or after spawning (but consistently).
pub fn tick_spawn_animations(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    if s.spawn_animations.is_empty() { return; }

    // Trigger the drop-in from the player's position plus a speed-proportional
    // lookahead (the merge_test mechanic), not from a fixed band at the camera's
    // right edge. This makes the fly-in begin as the object approaches the
    // visible area, so it visibly flies into place as the player advances
    // instead of popping in mid-screen. It is also direction-aware: objects
    // already behind the player have long since started and settled, so going
    // left never re-triggers them.
    let zoom = c.camera().map(|cam| cam.zoom).unwrap_or(1.0).max(0.1);
    let visible_half_w = (VW * 0.5) / zoom;
    // Use the player's *effective* momentum cap (buffs/upgrades raise it above
    // MOMENTUM_CAP) so the lookahead keeps growing as the player gets faster
    // instead of saturating at the base cap — this is what keeps the fly-in
    // responsive to a player who has speeded up.
    let cap = player_max_momentum(&*s).max(1.0);
    let speed_t = (s.vx.abs() / cap).min(1.0);
    // Half the visible width, plus a speed-scaled extra so a fast player starts
    // the drop earlier and it settles before arrival.
    let trigger_ahead = visible_half_w + VW * speed_t * 0.5;
    let trigger_x = s.px + trigger_ahead;
    let vx_now = s.vx;
    for anim in s.spawn_animations.iter_mut() {
        if !anim.started && anim.target_x < trigger_x {
            anim.started = true;
            // Recompute the drop duration from the player's speed NOW, not the
            // (possibly stale) speed at generation time, so a player who sped
            // up en route gets a quick enough drop to settle before reaching it.
            anim.total = spawn_anim_ticks_for_speed(vx_now, cap);
        }
    }

    // Collect per-anim updates, then release the lock before touching game objects.
    // Tuple: (id, tx, y, rot, done, restore_platform, just_started, restore_rot_mom)
    let mut updates: Vec<(String, f32, f32, f32, bool, bool, bool, f32)> = Vec::new();
    for anim in s.spawn_animations.iter_mut() {
        if !anim.started { continue; }
        let just_started = anim.elapsed == 0;
        anim.elapsed += 1;
        let t = (anim.elapsed as f32 / anim.total as f32).min(1.0);
        // Cubic ease-out: fast start, slow finish.
        let ease = 1.0 - (1.0 - t).powi(3);
        let y   = anim.start_y  + (anim.target_y  - anim.start_y)  * ease;
        let rot = anim.start_rot + (anim.target_rot - anim.start_rot) * ease;
        let done = anim.elapsed >= anim.total;
        updates.push((
            anim.id.clone(),
            anim.target_x,
            if done { anim.target_y } else { y },
            if done { anim.target_rot } else { rot },
            done,
            anim.restore_platform,
            just_started,
            anim.restore_rotation_momentum,
        ));
    }
    s.spawn_animations.retain(|a| !a.started || a.elapsed < a.total);
    drop(s);

    for (id, tx, y, rot, done, restore_platform, just_started, restore_rot_mom) in updates {
        if let Some(obj) = c.get_game_object_mut(&id) {
            if just_started {
                obj.visible = true;
                if restore_rot_mom != 0.0 {
                    obj.rotation_momentum = restore_rot_mom;
                }
            }
            obj.position.0 = tx;
            obj.position.1 = y;
            // Spinners use rotation_momentum for continuous spin — don't
            // overwrite their rotation with the animation easing value.
            if restore_rot_mom == 0.0 {
                obj.rotation = rot;
            }
            if done && restore_platform {
                obj.is_platform = true;
            }
        }
    }
}

/// The comet's frames and its warning pictures, decoded ahead of the first comet.
pub struct CometAssets {
    gif: Option<crate::stepped_gif::SteppedGif>,
    warnings: Vec<fn() -> Image>,
}

impl CometAssets {
    /// Decodes them off the frame; on the web a GIF frame or one warning picture per step
    /// (decoded in one job they held the frame after PLAY for ~57 ms).
    pub fn preload() {
        crate::web_steps::WebSteps::run("comet_warm", || {
            let mut assets = Self::new();
            move || assets.step()
        });
    }

    fn new() -> Self {
        let gif = if COMET_TEMPLATE.get().is_some() { None } else { Self::decode() };
        Self { gif, warnings: vec![warn_img_dark, warn_img_light, warn_img_dark_explode, warn_img_light_explode] }
    }

    /// The comet's GIF, its frames at their own size (pixel art: the GPU enlarges them).
    fn decode() -> Option<crate::stepped_gif::SteppedGif> {
        crate::stepped_gif::SteppedGif::pixel_art(include_bytes!("../../../assets/comet.gif"), (COMET_SIZE, COMET_SIZE))
    }

    /// The comet's animation decoded here and now (a comet came before the warm-up had it).
    fn sprite_now() -> Option<AnimatedSprite> {
        let mut decode = Self::decode()?;
        while !decode.step(|_| {}).ok()? {}
        decode.finish(COMET_FPS)
    }

    /// Decodes one GIF frame or one warning picture; true once all are in.
    fn step(&mut self) -> bool {
        if let Some(decode) = self.gif.as_mut() {
            let decoded = decode.step(|_| {});
            if !matches!(decoded, Ok(false)) {
                let anim = self.gif.take().filter(|_| decoded.is_ok()).and_then(|done| done.finish(COMET_FPS));
                if let Some(anim) = anim { let _ = COMET_TEMPLATE.set(anim); }
            }
            return false;
        }
        self.warnings.pop().is_none_or(|warm| {
            let _ = warm();
            false
        })
    }
}

/// Spawn one meteor arriving from `angle_deg`, measured on screen: 0 is from
/// the right, 90 from directly overhead, 180 from the left.
///
/// The comet system already supported this and nothing used it. `h_offset` and
/// `v_offset` are not a position — `warn_dir_and_center` normalises them into a
/// direction and projects the warning onto the correct screen edge — but every
/// caller passed a large positive `v_offset`, so every comet in the game came
/// from overhead with a bit of lean. Feeding it a real angle makes the warning,
/// the entry point and the travel direction all follow for free.
///
/// `v_offset` carries the gravity sign because `warn_dir_and_center` applies
/// `-v_offset * gravity_dir`, which keeps comets falling from "away from the
/// floor" under a gravity flip. Sampled here at spawn; a flip during the
/// two-second warning mirrors the meteor vertically, which is the same rule the
/// rest of the comet system follows.
pub fn spawn_comet_from_angle(c: &mut Canvas, st: &Arc<Mutex<State>>, angle_deg: f32) -> bool {
    let theta = angle_deg.to_radians();
    let (dir_x, dir_y) = (theta.cos(), -theta.sin());
    let gravity_dir = { let s = st.lock().unwrap(); s.gravity_dir };
    let h = dir_x * COMET_SPAWN_SPREAD;
    let v = -dir_y * gravity_dir * COMET_SPAWN_ABOVE;
    spawn_comet_with_offsets(c, st, h, v)
}

pub fn spawn_debug_comet(c: &mut Canvas, st: &Arc<Mutex<State>>) -> bool {
    let (h_offset, v_offset) = {
        let mut s = st.lock().unwrap();
        (
            lcg_range(&mut s.seed, -COMET_SPAWN_SPREAD, COMET_SPAWN_SPREAD),
            lcg_range(&mut s.seed, COMET_SPAWN_ABOVE, COMET_SPAWN_ABOVE + COMET_SPAWN_ABOVE_EXTRA),
        )
    };
    spawn_comet_with_offsets(c, st, h_offset, v_offset)
}

/// Shared body: acquire a comet + warning from the pools and arm the warning.
/// The offsets are an incoming DIRECTION, not a position — see
/// `spawn_comet_from_angle`.
fn spawn_comet_with_offsets(
    c: &mut Canvas,
    st: &Arc<Mutex<State>>,
    h_offset: f32,
    v_offset: f32,
) -> bool {
    let mut s = st.lock().unwrap();
    let Some(comet_id) = s.comet_free.pop() else { return false; };
    let Some(warn_id) = s.warn_free.pop() else {
        s.comet_free.push(comet_id);
        return false;
    };

    // Warning indicator: follows player each tick, centered on comet spawn offset.
    let init_warn_x = s.px + h_offset - COMET_WARN_W * 0.5;
    let init_warn_y = s.py - v_offset - COMET_WARN_H * 0.5;

    s.comet_warn_live.push(CometWarn {
        warn_obj_id: warn_id.clone(),
        comet_id:    comet_id.clone(),
        timer:       0,
        h_offset,
        v_offset,
    });
    drop(s);

    if let Some(obj) = c.get_game_object_mut(&warn_id) {
        obj.set_image(warn_img_dark());
        obj.position = (init_warn_x, init_warn_y);
        obj.size = (COMET_WARN_W, COMET_WARN_H);
        obj.gravity = 0.0;
        obj.momentum = (0.0, 0.0);
        obj.rotation_momentum = 0.0;
        obj.rotation = 0.0;
        obj.visible = true;
    }

    true
}

/// Debug helper: spawn one special green grab hook near the player when requested.
/// Returns true if a hook was spawned, false if no pooled hook was available.
pub fn spawn_debug_special_hook(c: &mut Canvas, st: &Arc<Mutex<State>>) -> bool {
    let mut s = st.lock().unwrap();
    let Some(id) = s.pool_free.pop() else { return false; };

    let hx = s.px + VW * 0.24;
    let hy = (s.py - 260.0).clamp(HOOK_Y_MIN, HOOK_Y_MAX);

    s.live_hooks.push(id.clone());
    // Auxiliary hook: borrows a pool slot but must not advance the chain
    // frontier (see `spawn_upgrade_nodes`).
    s.last_hook_y = hy;
    s.world_sampler.add(hx, hy);
    s.spawn_animations.retain(|a| a.id != id);
    drop(s);

    if let Some(obj) = c.get_game_object_mut(&id) {
        obj.visible = true;
        obj.position = (hx - HOOK_ARTIFACT_R, hy - HOOK_ARTIFACT_R);
        obj.size = (HOOK_ARTIFACT_R * 2.0, HOOK_ARTIFACT_R * 2.0);
        obj.gravity = 0.0;
        obj.momentum = (0.0, 0.0);
        obj.rotation_momentum = 0.0;
        obj.collision_mode = CollisionMode::NonPlatform;
        obj.clear_glow();
        obj.tags.retain(|t| t != SPECIAL_HOOK_TAG);
        obj.tags.push(SPECIAL_HOOK_TAG.into());
        obj.set_animation(hook_artifact_green_anim());
        c.set_var("special_hook_last_x", Value::F32(hx));
        true
    } else {
        // Return hook id back to pool if object lookup failed unexpectedly.
        let mut s = st.lock().unwrap();
        s.live_hooks.retain(|n| n != &id);
        s.pool_free.push(id);
        false
    }
}

/// Debug helper: spawn one extended red grab hook near the player when requested.
/// Returns true if a hook was spawned, false if no pooled hook was available.
pub fn spawn_debug_extended_hook(c: &mut Canvas, st: &Arc<Mutex<State>>) -> bool {
    let mut s = st.lock().unwrap();
    let Some(id) = s.pool_free.pop() else { return false; };

    let hx = s.px + VW * 0.24;
    let hy = (s.py - 260.0).clamp(HOOK_Y_MIN, HOOK_Y_MAX);

    s.live_hooks.push(id.clone());
    // Auxiliary hook: borrows a pool slot but must not advance the chain
    // frontier (see `spawn_upgrade_nodes`).
    s.last_hook_y = hy;
    s.world_sampler.add(hx, hy);
    s.spawn_animations.retain(|a| a.id != id);
    drop(s);

    if let Some(obj) = c.get_game_object_mut(&id) {
        obj.visible = true;
        obj.position = (hx - HOOK_R, hy - HOOK_R);
        obj.size = (HOOK_R * 2.0, HOOK_R * 2.0);
        obj.animated_sprite = None;
        obj.gravity = 0.0;
        obj.momentum = (0.0, 0.0);
        obj.rotation_momentum = 0.0;
        obj.collision_mode = CollisionMode::NonPlatform;
        obj.clear_glow();
        obj.tags.retain(|t| t != EXTENDED_HOOK_TAG);
        obj.tags.push(EXTENDED_HOOK_TAG.into());
        obj.set_image(hook_img(C_HOOK_EXTENDED.0, C_HOOK_EXTENDED.1, C_HOOK_EXTENDED.2));
        c.set_var("extended_hook_last_x", Value::F32(hx));
        true
    } else {
        // Return hook id back to pool if object lookup failed unexpectedly.
        let mut s = st.lock().unwrap();
        s.live_hooks.retain(|n| n != &id);
        s.pool_free.push(id);
        false
    }
}

pub fn tick_spawning(
    c: &mut Canvas,
    st: &Arc<Mutex<State>>,
    coin_spawn_image: &Image,
    coin_spawn_anim: &Option<AnimatedSprite>,
    tech_bounce_img: &Image,
    tech_bounce_img_flipped: &Image,
    pad_thruster_static_img: &Image,
    pad_thruster_anim_template: Option<&AnimatedSprite>,
    pad_thruster_anim_template_flipped: Option<&AnimatedSprite>,
) {
    if st.lock().unwrap().in_space_mode {
        return;
    }
    // No normal spawning inside the boss arena.
    if st.lock().unwrap().boss_active {
        tick_spawn_animations(c, st);
        return;
    }

    // Evict Poisson-disk points that have scrolled far behind the player.
    {
        let mut s = st.lock().unwrap();
        let evict_x = s.px - 15_000.0;
        s.world_sampler.evict_before(evict_x);
    }
    spawn_hooks(c, st);
    if matches!(c.get_var("spawn_pads_on"), Some(Value::Bool(true)) | None) {
        spawn_pads(c, st, tech_bounce_img, tech_bounce_img_flipped, pad_thruster_static_img, pad_thruster_anim_template, pad_thruster_anim_template_flipped);
    }
    if matches!(c.get_var("spawn_spinners_on"), Some(Value::Bool(true)) | None) {
        spawn_spinners(c, st);
    }
    if matches!(c.get_var("spawn_coins_on"), Some(Value::Bool(true)) | None) {
        spawn_coins(c, st, coin_spawn_image, coin_spawn_anim);
    }
    // Gravity flips are the Gravity Weaver's alone: the flip pickups never
    // turn up outside a boss fight (in any mode).
    let _ = spawn_flips;
    if matches!(c.get_var("spawn_score_x2_on"), Some(Value::Bool(true)) | None) {
        spawn_score_x2(c, st);
    }
    if matches!(c.get_var("spawn_zero_g_on"), Some(Value::Bool(true)) | None) {
        spawn_zero_g(c, st);
    }
    spawn_gates(c, st);
    if matches!(c.get_var("spawn_gwells_on"), Some(Value::Bool(true)) | None) {
        spawn_gravity_wells(c, st);
    }
    if matches!(c.get_var("spawn_turrets_on"), Some(Value::Bool(true)) | None) {
        spawn_turrets(c, st);
    }
    spawn_rocket_pads(c, st);
    spawn_main_asteroids(c, st);
    // Gravity cannons are off: no more spawn (the code stays, unused).
    let _ = super::gravity_cannon::spawn_cannons;
    // Auto-comet: counts down and fires with 50% chance.
    spawn_auto_comet(c, st);
    tick_spawn_animations(c, st);
}

/// Automatically attempt to spawn a comet on a timer. 50% chance each interval.
fn spawn_auto_comet(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let burst = {
        let mut s = st.lock().unwrap();
        // Comets join the run at minute 36.
        if !hazards::hazard_active(s.distance, Hazard::Comet) {
            s.comet_spawn_timer = 0;
            return;
        }
        if s.comet_spawn_timer > 0 {
            s.comet_spawn_timer -= 1;
            return;
        }
        let distance = s.distance;
        // Waves start far apart and rarely fire; by maturity they are frequent
        // and near-certain.
        let interval = hazards::comet_interval(distance, COMET_SPAWN_INTERVAL);
        let jitter = lcg_range(&mut s.seed, 0.0, interval as f32 * 0.5) as u32;
        s.comet_spawn_timer = interval + jitter;
        if lcg(&mut s.seed) >= hazards::comet_fire_chance(distance) {
            return;
        }
        // One comet at introduction, up to three back to back at maturity.
        hazards::comet_burst_count(distance)
    };

    // Stagger the burst so the members arrive in sequence rather than as one
    // wide wall — a wall has no gap to swing through, which is the difference
    // between "harder" and "unfair".
    for i in 0..burst {
        if !spawn_debug_comet(c, st) {
            break;
        }
        if i + 1 < burst {
            let mut s = st.lock().unwrap();
            if let Some(w) = s.comet_warn_live.last_mut() {
                // Push each successive warning later in its telegraph.
                w.timer = w.timer.saturating_sub(COMET_BURST_STAGGER * (i + 1));
            }
        }
    }
}

fn circle_overlaps_aabb(cx: f32, cy: f32, r: f32, x: f32, y: f32, w: f32, h: f32) -> bool {
    let closest_x = cx.clamp(x, x + w);
    let closest_y = cy.clamp(y, y + h);
    let dx = cx - closest_x;
    let dy = cy - closest_y;
    dx * dx + dy * dy <= r * r
}

fn hook_overlaps_hazards(c: &Canvas, s: &State, hx: f32, hy: f32) -> bool {
    let r = HOOK_R;

    for pad_name in &s.pad_live {
        if let Some(pad) = c.get_game_object(pad_name) {
            if circle_overlaps_aabb(
                hx,
                hy,
                r,
                pad_collision_left(pad.position.0),
                pad.position.1,
                pad_collision_w(),
                PAD_H,
            ) {
                return true;
            }
        }
    }

    // Spinners: use 2× their visual radius as the exclusion zone so that
    // find_safe_hook_position avoids the full danger area from the start.
    let spinner_excl_r = SPINNER_W; // 2 × (SPINNER_W * 0.5)
    for spinner_name in &s.spinner_live {
        if let Some(spinner) = c.get_game_object(spinner_name) {
            let scx = spinner.position.0 + SPINNER_W * 0.5;
            let scy = spinner.position.1 + SPINNER_H * 0.5;
            let dx = hx - scx;
            let dy = hy - scy;
            if dx * dx + dy * dy < spinner_excl_r * spinner_excl_r {
                return true;
            }
        }
    }

    // Gravity wells: use 2× gwell radius + HOOK_R as the exclusion zone.
    for gwell_name in &s.gwell_live {
        if let Some(gwell) = c.get_game_object(gwell_name) {
            let gcx = gwell.position.0 + gwell.size.0 * 0.5;
            let gcy = gwell.position.1 + gwell.size.1 * 0.5;
            let gr = gwell.size.0.min(gwell.size.1) * 0.5;
            let dx = hx - gcx;
            let dy = hy - gcy;
            let excl_r = gr * 2.0 + HOOK_R;
            if dx * dx + dy * dy <= excl_r * excl_r {
                return true;
            }
        }
    }

    false
}

/// Search for a placement clear of pads, spinners and gravity wells that is
/// STILL REACHABLE from the previously placed node at `(prev_x, prev_y)`.
///
/// Two things changed here after the reach audit:
///
///  * Every candidate is rejected if it leaves the hop envelope. The old
///    version searched ±620 px of pure Y offset with no reference to the
///    previous node, which is how a correctly generated hop turned into an
///    810–1140 px gap on the way to the screen.
///  * Candidates may now move in X as well as Y, and pulling a node *back*
///    toward the previous one is tried before large vertical offsets. Reducing
///    dx widens the vertical budget (the envelope is an ellipse), so a backward
///    nudge often unblocks a placement that no amount of vertical travel could.
///
/// Returns `None` when nothing clears, and the caller keeps the base position —
/// overlapping a hazard is recoverable, an unreachable node is not.
fn find_safe_hook_position(
    c: &Canvas,
    s: &State,
    base_x: f32,
    base_y: f32,
    prev_x: f32,
    prev_y: f32,
) -> Option<(f32, f32)> {
    // (x offset, y offset), ordered cheapest-looking first.
    const CANDIDATES: &[(f32, f32)] = &[
        (0.0, 0.0),
        (0.0, -100.0),
        (0.0, 100.0),
        (0.0, -220.0),
        (0.0, 220.0),
        (-90.0, -220.0),
        (-90.0, 220.0),
        (0.0, -300.0),
        (0.0, 300.0),
        (-180.0, -300.0),
        (-180.0, 300.0),
        (-180.0, -420.0),
        (-180.0, 420.0),
        (-280.0, -420.0),
        (-280.0, 420.0),
        (-280.0, -520.0),
        (-280.0, 520.0),
        (-380.0, -560.0),
        (-380.0, 560.0),
    ];

    for (dx, dy) in CANDIDATES {
        let hx = base_x + dx;
        // Never let avoidance walk a node backwards past the previous one.
        if hx <= prev_x + HOOK_MIN_REACH * 0.5 {
            continue;
        }
        let hy = (base_y + dy).clamp(HOOK_Y_MIN, HOOK_Y_MAX);
        if !hop_is_reachable(hx - prev_x, hy - prev_y) {
            continue;
        }
        if !hook_overlaps_hazards(c, s, hx, hy) {
            return Some((hx, hy));
        }
    }
    None
}

// ── Hooks ─────────────────────────────────────────────────────────────────────

fn spawn_hooks(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    // ── Chain-frontier repair ────────────────────────────────────────────
    // `rightmost_x` is how far the grab-node CHAIN extends, and it gates this
    // spawner. `gen_head_x` is how far the chain has been PLANNED, and the
    // spawner only ever places specs the generator already produced — so
    // `rightmost_x <= gen_head_x` holds by construction, whatever the player
    // does. Anything above that is some other system having written the chain
    // frontier, which silently switches world generation off until the player
    // walks the difference.
    //
    // That is not hypothetical: `spawn_upgrade_nodes` used to advance the
    // frontier to a companion node placed up to 55 000 px ahead, killing hook
    // generation from the first second of every run. Five call sites borrow
    // from the shared hook pool and a sixth is easy to add, so the invariant is
    // repaired here rather than only fixed at each site.
    {
        let mut s = st.lock().unwrap();
        if s.rightmost_x > s.gen_head_x {
            s.rightmost_x = s.gen_head_x;
            s.frontier_repairs = s.frontier_repairs.saturating_add(1);
            let n = s.frontier_repairs as i32;
            drop(s);
            c.set_var("frontier_repairs", Value::I32(n));
        }
    }

    {
        let s = st.lock().unwrap();
        let ahead = s.rightmost_x - s.px;
        drop(s);
        c.set_var("hook_frontier_ahead", Value::F32(ahead));
    }

    // Read asteroid mode once from canvas before locking State.
    let asteroid_mode = c.get_bool("asteroid_hooks_on");
    let mut last_special_x = c.get_var("special_hook_last_x").and_then(|v| {
        if let Value::F32(x) = v {
            Some(x)
        } else if let Value::F64(x) = v {
            Some(x as f32)
        } else {
            None
        }
    });
    let mut s = st.lock().unwrap();
    let mut hooks_spawned = 0usize;
    while hooks_spawned < HOOKS_SPAWN_BUDGET_PER_TICK
        && !s.pending.is_empty()
        && !s.pool_free.is_empty()
        && s.rightmost_x < s.px + GEN_AHEAD
    {
        let spec = s.pending.pop_front().unwrap();
        let Some(id) = s.pool_free.pop() else { break; };

        let mut hx = spec.x;
        let mut hy = spec.y;

        // The node this hop is measured against is the last one actually
        // PLACED, which is not the one the generator proposed — everything
        // below is free to move `hy`, and used to do so without ever checking
        // the result against it.
        let (prev_x, prev_y) = (s.last_hook_x, s.last_hook_y);
        let has_prev = prev_y.is_finite() && prev_x.is_finite() && hx > prev_x;
        if has_prev {
            // A hop that starts out too long in X can never be rescued in Y,
            // so shorten it here rather than clamping a doomed value later.
            hx = hx.min(max_reachable_x(prev_x));
        }

        // Collect spinner, pad, and gwell positions before the relocation loops
        // so we can draw from s.seed (mut) without holding borrow conflicts.
        let spinner_positions: Vec<(f32, f32)> = s.spinner_live.iter()
            .filter_map(|name| c.get_game_object(name)
                .map(|o| (o.position.0 + SPINNER_W * 0.5,
                          o.position.1 + SPINNER_H * 0.5)))  // (cx, center_y)
            .collect();

        let pad_positions: Vec<(f32, f32)> = s.pad_live.iter()
            .filter_map(|name| c.get_game_object(name)
                .map(|o| (o.position.0 + PAD_W * 0.5,   // pad centre x
                          o.position.1)))               // pad top y
            .collect();

        // (centre_x, centre_y, radius) for every live gwell.
        let gwell_positions: Vec<(f32, f32, f32)> = s.gwell_live.iter()
            .filter_map(|name| c.get_game_object(name)
                .map(|o| (
                    o.position.0 + o.size.0 * 0.5,
                    o.position.1 + o.size.1 * 0.5,
                    o.size.0.min(o.size.1) * 0.5,
                )))
            .collect();

        // Initial pad clearance check (run before find_safe first pass).
        for (pad_cx, pad_top) in &pad_positions {
            if (hx - pad_cx).abs() < PAD_W && hy > pad_top - HOOK_PAD_CLEAR_Y {
                hy = (pad_top - HOOK_PAD_CLEAR_Y).clamp(HOOK_Y_MIN, HOOK_Y_MAX);
            }
        }

        let (search_prev_x, search_prev_y) = if has_prev {
            (prev_x, prev_y)
        } else {
            // No previous node yet: allow the full envelope around the base.
            (hx - HOP_REACH_X * 0.5, hy)
        };
        if let Some((safe_hx, safe_hy)) =
            find_safe_hook_position(c, &s, hx, hy, search_prev_x, search_prev_y)
        {
            hx = safe_hx;
            hy = safe_hy;
        }

        // Hard rule: no gap between grab nodes. Instead of discarding a hook
        // that lands too close in Y to the previous, push its Y far enough away.
        // Only for nodes close together sideways: a level run of well-spaced
        // nodes (a "glide" pattern) is a shape, not a stack.
        if (hy - s.last_hook_y).abs() < HOOK_CLOSE_Y_THRESHOLD && (!has_prev || (hx - prev_x).abs() < HOOK_MIN_REACH) {
            let above = s.last_hook_y - HOOK_CLOSE_Y_THRESHOLD;
            let below = s.last_hook_y + HOOK_CLOSE_Y_THRESHOLD;
            let pushed = if above >= HOOK_Y_MIN { above } else { below.min(HOOK_Y_MAX) };
            // Only take the push if it stays reachable. A stacked pair of nodes
            // is a cosmetic problem; an unreachable one ends the run.
            if !has_prev || hop_is_reachable(hx - prev_x, pushed - prev_y) {
                hy = pushed;
            }
        }
        hy = hy.clamp(HOOK_Y_MIN, HOOK_Y_MAX);

        // ── Final exclusion pass (after ALL Y adjustments) ────────────────────
        // Safety net: if any post-find adjustments (HOOK_CLOSE_Y_THRESHOLD, etc.)
        // moved the hook back inside a 2× exclusion zone, push it out again.
        // Uses geometrically correct half-chord math so the result is ALWAYS
        // outside the circle even when clamping to HOOK_Y_MIN restricts motion.

        // Spinners: 2× visual radius (SPINNER_W = 2 × SPINNER_W*0.5)
        let spinner_excl_r: f32 = SPINNER_W;
        for (scx, scenter_y) in &spinner_positions {
            let dx = hx - scx;
            // If the hook's X is already outside the circle, no conflict.
            if dx.abs() >= spinner_excl_r { continue; }
            let dy = hy - scenter_y;
            if dx * dx + dy * dy >= spinner_excl_r * spinner_excl_r { continue; }

            // Compute the vertical distance to the circle edge at this X.
            let half_chord = (spinner_excl_r * spinner_excl_r - dx * dx).sqrt();
            // Prefer pushing above; fall back to below if HOOK_Y_MIN is inside the ring.
            let safe_above = scenter_y - half_chord - HOOK_R;
            let safe_below = scenter_y + half_chord + HOOK_R;

            if safe_above >= HOOK_Y_MIN {
                hy = safe_above;
            } else {
                // Above is impossible (ring reaches HOOK_Y_MIN); go below.
                hy = safe_below.min(HOOK_Y_MAX);
            }
        }

        // Gravity wells: 2× gwell radius + HOOK_R
        for (gcx, gcy, gr) in &gwell_positions {
            let excl_r = gr * 2.0 + HOOK_R;
            let dx = hx - gcx;
            if dx.abs() >= excl_r { continue; }
            let dy = hy - gcy;
            if dx * dx + dy * dy >= excl_r * excl_r { continue; }

            let half_chord = (excl_r * excl_r - dx * dx).sqrt();
            let safe_above = gcy - half_chord;
            let safe_below = gcy + half_chord;

            if safe_above >= HOOK_Y_MIN {
                hy = safe_above;
            } else {
                hy = safe_below.min(HOOK_Y_MAX);
            }
        }
        hy = hy.clamp(HOOK_Y_MIN, HOOK_Y_MAX);

        // In flipped gravity, map hy → VH - hy - HOOK_R for the visual target.
        // Ensure hy >= HOOK_R so the hook doesn't sit at or below the floor.
        if s.gravity_dir < 0.0 { hy = hy.max(HOOK_R); }

        // ── Reach backstop ───────────────────────────────────────────────────
        // Last word on placement. Every pass above (pad clearance, the safe
        // search, anti-stacking, the spinner and gravity-well half-chord
        // pushes, the band clamp, the flipped-gravity floor) can move `hy`, and
        // several of them can move it far. Whatever they decided, the node ends
        // up somewhere the player can actually reach from the previous one.
        if has_prev {
            hy = clamp_into_envelope(prev_x, prev_y, hx, hy).clamp(HOOK_Y_MIN, HOOK_Y_MAX);
        }

        // `gen_head_y` is deliberately NOT rewritten here. It is the head of the
        // pending queue, which runs ~40 nodes ahead of this one, so assigning
        // the just-placed Y to it would splice the generator back behind its own
        // queue. The queue stays a nominal proposal line and the backstop above
        // is what makes each real placement reachable; when avoidance displaces
        // a node the next hop simply springs back toward that line.
        // A payoff's launch: owe a coin trail along the flight to it (the
        // world is not flipped then; flipped, the arc would hang wrong).
        if spec.launch && has_prev && s.gravity_dir > 0.0 {
            s.reward_arcs.push_back((prev_x, prev_y, hx, hy));
        }
        s.last_hook_x = hx;
        s.last_hook_y = hy;
        s.live_hooks.push(id.clone());
        if hx > s.rightmost_x { s.rightmost_x = hx; }
        hooks_spawned += 1;
        s.world_sampler.add(hx, hy);

        let rolled_special = lcg(&mut s.seed) < SPECIAL_HOOK_SPAWN_CHANCE;
        let has_special_gap = last_special_x
            .map(|prev_x| (hx - prev_x).abs() >= SPECIAL_HOOK_MIN_X_GAP)
            .unwrap_or(true);
        let is_special_hook = rolled_special && has_special_gap;
        if is_special_hook {
            last_special_x = Some(hx);
            c.set_var("special_hook_last_x", Value::F32(hx));
        }

        let rolled_extended = lcg(&mut s.seed) < EXTENDED_HOOK_SPAWN_CHANCE;
        let last_extended_x = c.get_var("extended_hook_last_x").and_then(|v| {
            if let Value::F32(x) = v {
                Some(x)
            } else if let Value::F64(x) = v {
                Some(x as f32)
            } else {
                None
            }
        });
        let has_extended_gap = last_extended_x
            .map(|prev_x| (hx - prev_x).abs() >= EXTENDED_HOOK_MIN_X_GAP)
            .unwrap_or(true);
        let is_extended_hook = rolled_extended && has_extended_gap && !is_special_hook;
        if is_extended_hook {
            c.set_var("extended_hook_last_x", Value::F32(hx));
        }

        // Buff hooks are a boss-arena mechanic only (spawn_arena_tether_nodes
        // makes every 3rd node a buff node). Keep the RNG draw so level layout
        // is unchanged, but never spawn a buff node from the normal generator.
        let _rolled_buff = lcg(&mut s.seed) < BUFF_HOOK_SPAWN_CHANCE;
        let is_buff_hook = false;

        // Shielded nodes are placed on a fixed node-count cadence, NOT a
        // probability roll. A solar flare must never fire into a stretch with
        // no shelter in it, and a deterministic cadence makes that guarantee
        // structural instead of a race against RNG. `solar.rs` still checks
        // that a shelter is actually in range before starting a telegraph.
        // Not until flares are near: shelters from the start of a run were a
        // gold node with nothing to shelter from for a million px. They begin
        // a stretch before the first flare, so it never fires into none.
        let flares_near = s.distance + FLARE_SHELTER_LEAD
            >= crate::hazards::stage(crate::hazards::Hazard::SolarFlare).introduce_distance();
        let shield_due = flares_near && (hx - s.last_shield_x) >= SHIELD_NODE_X_GAP;
        let is_shield_hook = shield_due && !is_special_hook
            && !is_extended_hook && !is_buff_hook;
        if is_shield_hook {
            s.last_shield_x = hx;
            c.set_var("shield_hook_last_x", Value::F32(hx));
        }

        let hook_half = if asteroid_mode || is_special_hook {
            HOOK_ARTIFACT_R
        } else {
            HOOK_R
        };

        // Enqueue drop-in animation, gravity-aware entry direction.
        let start_rot   = lcg_range(&mut s.seed, -80.0, 80.0);
        let target_x    = hx - hook_half;
        let gravity_dir = s.gravity_dir;
        // target_y: where the hook rests.  hook_start_y: where it begins off-screen.
        let (target_y, hook_start_y) = if gravity_dir < 0.0 {
            let ty = VH - hy - hook_half;   // mirrored position for flipped gravity
            (ty, ty + SPAWN_ANIM_DROP)      // enter from below screen
        } else {
            // For asteroid hooks clamp so the top edge never goes above y = -600.
            let ty = if asteroid_mode {
                (hy - hook_half).max(-600.0)
            } else {
                hy - hook_half
            };
            (ty, ty - SPAWN_ANIM_DROP)      // enter from above screen
        };
        let anim_ticks = spawn_anim_ticks_for_speed(s.vx, player_max_momentum(&*s));
        s.spawn_animations.push(SpawnAnim {
            id: id.clone(),
            target_x, target_y,
            start_y:  hook_start_y,
            start_rot,    target_rot: 0.0,
            elapsed: 0,   total: anim_ticks,
            restore_platform: false,
            started: false,
            restore_rotation_momentum: 0.0,
        });

        let zone_idx = zone_index_for_distance(s.distance);
        drop(s);

        let asteroid_mode = asteroid_mode; // shadowed for clarity inside drop scope
        if let Some(obj) = c.get_game_object_mut(&id) {
            // Start off-screen on the gravity-entry side; tick_spawn_animations moves it.
            obj.position = (hx - hook_half, hook_start_y);
            obj.visible = false; // hidden until animation starts
            // Clear EVERY kind tag, not just two. These objects come from a
            // pool: a hook recycled from a previous shielded or buff node kept
            // its tag, so an ordinary node could still read as shelter.
            obj.tags.retain(|t| {
                t != SPECIAL_HOOK_TAG && t != EXTENDED_HOOK_TAG
                    && t != BUFF_HOOK_TAG && t != SHIELD_HOOK_TAG
            });
            // Special KINDS are checked before the asteroid-mode presentation.
            // With the chain the other way round, `asteroid_mode && !is_special`
            // swallowed every buff and shielded node — and `asteroid_hooks_on`
            // is set unconditionally at scene entry, so shielded nodes have
            // never once existed in the built game. Their tag was computed,
            // recorded in `shield_hook_last_x`, and then thrown away here.
            if is_special_hook {
                // Green special hook — uses the green artifact gif.
                obj.tags.push(SPECIAL_HOOK_TAG.into());
                obj.size = (HOOK_ARTIFACT_R * 2.0, HOOK_ARTIFACT_R * 2.0);
                obj.set_animation(hook_artifact_green_anim());
                obj.gravity = 0.0;
                obj.momentum = (0.0, 0.0);
                obj.rotation_momentum = 0.0;
                obj.collision_mode = CollisionMode::NonPlatform;
            } else if is_buff_hook {
                // Cyan buff tether node — grants a timed buff on grab.
                obj.size = (HOOK_R * 2.0, HOOK_R * 2.0);
                obj.tags.retain(|t| t != BUFF_HOOK_TAG);
                obj.tags.push(BUFF_HOOK_TAG.into());
                obj.animated_sprite = None;
                obj.set_image(hook_img(C_BUFF_HOOK.0, C_BUFF_HOOK.1, C_BUFF_HOOK.2));
                obj.collision_mode = CollisionMode::NonPlatform;
                obj.set_glow(GlowConfig { color: Color(110, 230, 255, 255), width: 18.0 });
            } else if is_shield_hook {
                // Gold shielded node — the only shelter from a solar flare.
                obj.size = (HOOK_R * 2.0, HOOK_R * 2.0);
                obj.tags.push(SHIELD_HOOK_TAG.into());
                obj.animated_sprite = None;
                obj.set_image(hook_img(C_SHIELD_HOOK.0, C_SHIELD_HOOK.1, C_SHIELD_HOOK.2));
                obj.collision_mode = CollisionMode::NonPlatform;
                obj.set_glow(GlowConfig { color: Color(255, 215, 90, 220), width: 14.0 });
            } else if asteroid_mode {
                // Ordinary node, artifact presentation — stationary, animation
                // frozen until grabbed.
                obj.size = (HOOK_ARTIFACT_R * 2.0, HOOK_ARTIFACT_R * 2.0);
                obj.set_animation(hook_artifact_anim());
                obj.gravity = 0.0;
                obj.momentum = (0.0, 0.0);
                obj.rotation_momentum = 0.0;
                obj.collision_mode = CollisionMode::NonPlatform;
                if is_extended_hook {
                    obj.tags.push(EXTENDED_HOOK_TAG.into());
                }
            } else {
                obj.size = (HOOK_R * 2.0, HOOK_R * 2.0);
                if is_extended_hook {
                    obj.tags.push(EXTENDED_HOOK_TAG.into());
                }
                obj.animated_sprite = None;
                let (r, g, b) = hook_base_for_obj(obj, zone_idx);
                obj.set_image(hook_img(r, g, b));
                obj.collision_mode = CollisionMode::NonPlatform;
            }
            obj.clear_highlight();
        }

        s = st.lock().unwrap();

        // Generate more hooks when pending queue runs low.
        if s.pending.len() < 3 {
            let from_x = s.rightmost_x;
            let distance = s.distance;
            let mut seed = s.seed;
            let mut gen_head_x = s.gen_head_x;
            let mut gen_head_y = s.gen_head_y;
            let batch = gen_hook_batch(&mut seed, from_x, &mut gen_head_x, &mut gen_head_y, distance);
            s.seed = seed;
            s.gen_head_x = gen_head_x;
            s.gen_head_y = gen_head_y;
            s.pending.extend(batch);
        }
    }
    drop(s);
}

fn spawn_pads(
    c: &mut Canvas,
    st: &Arc<Mutex<State>>,
    tech_bounce_img: &Image,
    tech_bounce_img_flipped: &Image,
    pad_thruster_static_img: &Image,
    pad_thruster_anim_template: Option<&AnimatedSprite>,
    pad_thruster_anim_template_flipped: Option<&AnimatedSprite>,
) {
    let mut s = st.lock().unwrap();
    let mut pads_spawned = 0usize;
    while pads_spawned < PADS_SPAWN_BUDGET_PER_TICK
        && s.pad_rightmost < s.px + GEN_AHEAD
        && !s.pad_free.is_empty()
    {
        // Pads are the anti-fall net, so they run the SUPPORT curve: densest at
        // the start and thinning to a floor, never disappearing.
        let (glo, ghi) = hazards::support_gap_range(
            s.distance, Support::Pad, PAD_GAP_MIN, PAD_GAP_MAX);
        let gap = lcg_range(&mut s.seed, glo, ghi);
        let x = s.pad_rightmost + gap;
        let raw_y = {
            let mut seed = s.seed;
            let y = s.world_sampler.sample_y(&mut seed, x, PAD_Y_MIN, 1850.0, 20);
            s.seed = seed;
            y
        };
        let mut y = if s.gravity_dir < 0.0 { VH - raw_y - PAD_H } else { raw_y };

        // Pads must be at least PAD_BELOW_HOOK_Y_GAP below any nearby grab node.
        // The critical check is against s.pending (hooks queued but not yet
        // placed) because pads are generated far ahead — live_hooks only holds
        // hooks near the player's current position, which are too far behind to
        // be spatially relevant here.  We check both just to be safe.
        let pad_cx = x + PAD_W * 0.5;
        let mut min_pad_top: Option<f32> = None;

        for hook_name in &s.live_hooks {
            if let Some(hook_obj) = c.get_game_object(hook_name) {
                let hook_cx = hook_obj.position.0 + HOOK_R;
                if (pad_cx - hook_cx).abs() <= PAD_HOOK_NEAR_X {
                    let hook_cy = hook_obj.position.1 + HOOK_R;
                    let req = hook_cy + PAD_BELOW_HOOK_Y_GAP;
                    min_pad_top = Some(min_pad_top.map_or(req, |m: f32| m.max(req)));
                }
            }
        }
        for spec in &s.pending {
            if (pad_cx - spec.x).abs() <= PAD_HOOK_NEAR_X {
                let req = spec.y + PAD_BELOW_HOOK_Y_GAP;
                min_pad_top = Some(min_pad_top.map_or(req, |m: f32| m.max(req)));
            }
        }
        if let Some(req_top) = min_pad_top {
            y = y.max(req_top);
        }

        let Some(id) = s.pad_free.pop() else { break; };
        s.pad_live.push(id.clone());
        s.pad_rightmost = x;
        pads_spawned += 1;

        let is_mover = lcg(&mut s.seed) < 0.35;
        let (origin_x, amp, speed, phase) = if is_mover {
            let a = lcg_range(&mut s.seed, PAD_MOVE_RANGE * 0.3, PAD_MOVE_RANGE);
            let sp = lcg_range(&mut s.seed, PAD_MOVE_SPEED * 0.5, PAD_MOVE_SPEED * 1.5);
            let ph = lcg(&mut s.seed) * std::f32::consts::TAU;
            (x, a, sp, ph)
        } else {
            (x, 0.0, 0.0, 0.0)
        };
        s.pad_origins.push((id.clone(), origin_x, amp, speed, phase));

        // Drop-in animation: pad sweeps in from above (normal) or below (flipped).
        let start_rot = lcg_range(&mut s.seed, -40.0, 40.0);
        let anim_ticks = spawn_anim_ticks_for_speed(s.vx, player_max_momentum(&*s));
        let drop_sign: f32 = if s.gravity_dir < 0.0 { -1.0 } else { 1.0 };
        s.spawn_animations.push(SpawnAnim {
            id: id.clone(),
            target_x: x, target_y: y,
            start_y:      y - drop_sign * SPAWN_ANIM_DROP,
            start_rot,    target_rot: 0.0,
            elapsed: 0,   total: anim_ticks,
            restore_platform: false, // pads stay is_platform=false; bounce is handled manually
            started: false,
            restore_rotation_momentum: 0.0,
        });

        let zone_idx = zone_index_for_distance(s.distance);
        let _ = zone_idx; // reserved for future zone-tinted pads
        let s_gravity_dir = s.gravity_dir;
        drop(s);

        let drop_offset = if s_gravity_dir < 0.0 { SPAWN_ANIM_DROP } else { -SPAWN_ANIM_DROP };
        let pad_img = if s_gravity_dir < 0.0 { tech_bounce_img_flipped } else { tech_bounce_img };
        if let Some(obj) = c.get_game_object_mut(&id) {
            obj.position = (x, y + drop_offset); // start off-screen on the gravity-entry side
            obj.visible = false; // hidden until animation starts
            obj.animated_sprite = None;
            obj.rotation = 0.0;
            obj.layer = 2;
            obj.set_image(pad_img.clone());
        }
        ensure_pad_dynamic_outline(c, &id);
        let thr_id = pad_thruster_id(&id);
        if let Some(thr) = c.get_game_object_mut(&thr_id) {
            thr.position.0 = x + (PAD_W - PAD_THRUSTER_W) * 0.5;
            thr.position.1 = (y + drop_offset) + PAD_H - PAD_THRUSTER_HIDE_TOP - PAD_THRUSTER_RAISE_Y;
            thr.visible = false;
            thr.animated_sprite = None;
            thr.set_image(pad_thruster_static_img.clone());
            let thr_anim = if s_gravity_dir < 0.0 { pad_thruster_anim_template_flipped } else { pad_thruster_anim_template };
            if let Some(anim) = thr_anim {
                thr.set_animation(anim.clone());
            }
        }

        s = st.lock().unwrap();
    }
}

// ── Spinners ──────────────────────────────────────────────────────────────────

fn spawn_spinners(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    // Spinners are the first hazard to join the run (minute 5). Before that the
    // world is nodes, pads and high asteroids only.
    if !hazards::hazard_active(s.distance, Hazard::Spinner) {
        // Keep the frontier with the player so the first spinners appear AHEAD
        // of them rather than being backfilled across the whole opening.
        if s.spinner_rightmost < s.px { s.spinner_rightmost = s.px; }
        return;
    }
    let mut spinners_spawned = 0usize;
    while spinners_spawned < SPINNERS_SPAWN_BUDGET_PER_TICK
        && s.spinner_rightmost < s.px + GEN_AHEAD
        && !s.spinner_free.is_empty()
    {
        let (glo, ghi) = hazards::hazard_gap_range(
            s.distance, Hazard::Spinner, SPINNER_GAP_MIN, SPINNER_GAP_MAX, 2.4, 0.55);
        let gap = lcg_range(&mut s.seed, glo, ghi);
        let x = s.spinner_rightmost + gap;
        let y = {
            // Placement tightens with maturity: a newly introduced spinner is
            // biased toward the bottom of the band, where it is a sight before
            // it is a problem. A mature one can sit anywhere, including across
            // the line the player wants to swing through.
            let top = hazards::hazard_ramp(s.distance, Hazard::Spinner, 620.0, -50.0);
            let mut seed = s.seed;
            let sampled = s.world_sampler.sample_y(&mut seed, x, top, 1300.0, 20);
            s.seed = seed;
            sampled
        };
        let Some(id) = s.spinner_free.pop() else { break; };
        s.spinner_live.push(id.clone());
        s.spinner_rightmost = x;
        spinners_spawned += 1;

        let zone_idx = zone_index_for_distance(s.distance);
        let spin_dir = if lcg(&mut s.seed) < 0.5 { 1.0 } else { -1.0 };
        // A brand-new spinner turns slowly enough to read; a mature one is
        // faster than the zone alone would make it.
        let maturity = hazards::hazard_ramp(s.distance, Hazard::Spinner, 0.70, 1.35);
        let rot_speed = spinner_speed_for_zone(zone_idx) * spin_dir * maturity;

        // Vertical movement disabled — spinners always stay at their spawn Y.
        let _ = zone_idx;
        let (origin_y, amp, speed, phase) = (y, 0.0, 0.0, 0.0);
        s.spinner_origins.push((id.clone(), origin_y, amp, speed, phase));

        // Drop-in animation: spinner falls in from above while spinning.
        let start_rot = lcg_range(&mut s.seed, -120.0, 120.0);
        let anim_ticks = spawn_anim_ticks_for_speed(s.vx, player_max_momentum(&*s));
        s.spawn_animations.push(SpawnAnim {
            id: id.clone(),
            target_x: x, target_y: y,
            start_y:      y - SPAWN_ANIM_DROP,
            start_rot,    target_rot: 0.0,
            elapsed: 0,   total: anim_ticks,
            restore_platform: false,
            started: false,
            restore_rotation_momentum: rot_speed,
        });

        drop(s);

        if let Some(obj) = c.get_game_object_mut(&id) {
            let (r, g, b) = spinner_for_zone(zone_idx);
            obj.position = (x, y - SPAWN_ANIM_DROP); // start above screen (off-screen)
            obj.visible = true; // stay visible so physics bridge applies rotation_momentum
            obj.rotation_momentum = rot_speed; // spin immediately even before drop anim
            obj.set_image(Image { recolor: None, shape: ShapeType::Rectangle(0.0, (SPINNER_W, SPINNER_H), 0.0), image: spinner_cached(SPINNER_W as u32, SPINNER_H as u32, r, g, b), color: None });
        }

        s = st.lock().unwrap();
    }
}

// ── Coins ─────────────────────────────────────────────────────────────────────

/// A payoff launch's coin trail: how many coins, how far under the nodes'
/// line the flight runs, and how high it crests mid-gap.
const LAUNCH_TRAIL_COINS: usize = 7;
const LAUNCH_TRAIL_DROP: f32 = 260.0;
const LAUNCH_TRAIL_CREST: f32 = 300.0;

fn spawn_coins(
    c: &mut Canvas,
    st: &Arc<Mutex<State>>,
    coin_spawn_image: &Image,
    coin_spawn_anim: &Option<AnimatedSprite>,
) {
    let mut s = st.lock().unwrap();
    // Payoff launches first: a trail of coins along the flight between the
    // two nodes, rising to a crest and falling into the catch, so nailing the
    // launch is visibly paid. Random batches near it step aside (they place
    // from `coin_rightmost`, pushed past the trail).
    while s.coin_free.len() >= LAUNCH_TRAIL_COINS {
        let Some((x0, y0, x1, y1)) = s.reward_arcs.pop_front() else { break };
        let mut batch = Vec::new();
        for i in 0..LAUNCH_TRAIL_COINS {
            let u = 0.2 + 0.6 * i as f32 / (LAUNCH_TRAIL_COINS - 1) as f32;
            // The flight runs about a rope's length under the nodes' line,
            // cresting in the middle.
            let base = y0 + (y1 - y0) * u + LAUNCH_TRAIL_DROP;
            let y = base - LAUNCH_TRAIL_CREST * 4.0 * u * (1.0 - u);
            let x = x0 + (x1 - x0) * u;
            let Some(id) = s.coin_free.pop() else { break };
            s.coin_live.push(id.clone());
            batch.push((id, x, y, (i % 8) as usize));
        }
        s.coin_rightmost = s.coin_rightmost.max(x1);
        drop(s);
        for (id, cx, cy, phase) in &batch {
            if let Some(obj) = c.get_game_object_mut(id) {
                obj.position = (*cx - COIN_R, *cy - COIN_R);
                obj.visible = true;
                obj.set_image(coin_spawn_image.clone());
                if let Some(anim) = coin_spawn_anim {
                    if obj.animated_sprite.is_none() { obj.set_animation(anim.clone()); }
                    if let Some(a) = obj.animated_sprite.as_mut() { a.set_frame(*phase); }
                }
            }
        }
        s = st.lock().unwrap();
    }
    let mut batches = 0usize;
    while batches < COIN_BATCHES_BUDGET_PER_TICK
        && s.coin_rightmost < s.px + GEN_AHEAD
        && !s.coin_free.is_empty()
    {
        let gap = lcg_range(&mut s.seed, COIN_GAP_MIN, COIN_GAP_MAX);
        let desired_start_x = s.coin_rightmost + gap;
        let roll = lcg(&mut s.seed);
        let spawn_grid  = s.coin_free.len() >= COIN_GRID_COLS * COIN_GRID_ROWS
            && roll < COIN_GRID_CHANCE;
        let spawn_diamond = !spawn_grid
            && s.coin_free.len() >= COIN_DIAMOND_COUNT
            && roll < COIN_GRID_CHANCE + COIN_DIAMOND_CHANCE;
        let spawn_cross = !spawn_grid
            && !spawn_diamond
            && s.coin_free.len() >= COIN_CROSS_COUNT
            && roll < COIN_GRID_CHANCE + COIN_DIAMOND_CHANCE + COIN_CROSS_CHANCE;
        let spawn_array = !spawn_grid
            && !spawn_diamond
            && !spawn_cross
            && s.coin_free.len() >= COIN_ARRAY_COUNT
            && roll < COIN_GRID_CHANCE + COIN_DIAMOND_CHANCE + COIN_CROSS_CHANCE + COIN_ARRAY_CHANCE;
        let mut spawn_batch: Vec<(String, f32, f32, usize)> = Vec::new();
        let mut spawned_start_x = desired_start_x;
        let coin_anim_frames = coin_spawn_anim.as_ref().map(|a| a.frame_count().max(1)).unwrap_or(1);
        let array_phase_frame = (lcg(&mut s.seed) * coin_anim_frames as f32) as usize;

        if spawn_grid {
            let center_min = (COIN_ARRAY_Y_MIN + COIN_CURVE_RISE).min(COIN_ARRAY_Y_MAX);
            let center_raw_y = lcg_range(&mut s.seed, center_min, COIN_ARRAY_Y_MAX);
            let half_rows = (COIN_GRID_ROWS as f32 - 1.0) * 0.5;
            'grid: for gr in 0..COIN_GRID_ROWS {
                for gc in 0..COIN_GRID_COLS {
                    let x = spawned_start_x + gc as f32 * COIN_GRID_SPACING_X;
                    let row_offset = (gr as f32 - half_rows) * COIN_GRID_SPACING_Y;
                    let raw_y = center_raw_y + row_offset;
                    let y = if s.gravity_dir < 0.0 { VH - raw_y } else { raw_y };
                    let Some(id) = s.coin_free.pop() else { break 'grid; };
                    s.coin_live.push(id.clone());
                    spawn_batch.push((id, x, y, array_phase_frame.min(coin_anim_frames - 1)));
                }
            }
        } else {
            let mut best_anchor: Option<(f32, f32)> = None;
            let mut best_score = f32::INFINITY;
            let hook_ids = s.live_hooks.clone();
            for hid in &hook_ids {
                if let Some(hook_obj) = c.get_game_object(hid) {
                    let hcx = hook_obj.position.0 + HOOK_R;
                    let hcy = hook_obj.position.1 + HOOK_R;
                    let raw_y = if s.gravity_dir < 0.0 { VH - hcy } else { hcy };
                    let candidate_x = hcx + COIN_ARRAY_HOOK_DX;
                    if candidate_x < desired_start_x {
                        continue;
                    }
                    let score = (candidate_x - desired_start_x).abs();
                    if score < best_score {
                        best_score = score;
                        best_anchor = Some((hcx, raw_y));
                    }
                }
            }

            let center_raw_y = if let Some((hook_cx, raw_y)) = best_anchor {
                spawned_start_x = (hook_cx + COIN_ARRAY_HOOK_DX).max(desired_start_x);
                raw_y + COIN_ARRAY_HOOK_DY
            } else {
                let center_min = (COIN_ARRAY_Y_MIN + COIN_CURVE_RISE).min(COIN_ARRAY_Y_MAX);
                lcg_range(&mut s.seed, center_min, COIN_ARRAY_Y_MAX)
            };

            if spawn_diamond {
                let spacing = COIN_DIAMOND_SPACING;
                // True diamond (rhombus): 1-2-3-2-1 pattern, widest at centre row.
                let center_x = spawned_start_x + 2.0 * spacing;
                let positions = [
                    // tip – top
                    (center_x,                 center_raw_y - 2.0 * spacing),
                    // upper row
                    (center_x - spacing,       center_raw_y - spacing),
                    (center_x + spacing,       center_raw_y - spacing),
                    // centre row (widest)
                    (center_x - 2.0 * spacing, center_raw_y),
                    (center_x,                 center_raw_y),
                    (center_x + 2.0 * spacing, center_raw_y),
                    // lower row
                    (center_x - spacing,       center_raw_y + spacing),
                    (center_x + spacing,       center_raw_y + spacing),
                    // tip – bottom
                    (center_x,                 center_raw_y + 2.0 * spacing),
                ];
                for (x, raw_y) in positions {
                    let y = if s.gravity_dir < 0.0 { VH - raw_y } else { raw_y };
                    let Some(id) = s.coin_free.pop() else { break; };
                    s.coin_live.push(id.clone());
                    spawn_batch.push((id, x, y, array_phase_frame.min(coin_anim_frames - 1)));
                }
            } else if spawn_cross {
                let spacing = COIN_CROSS_SPACING;
                let center_x = spawned_start_x + spacing;
                let positions = [
                    (center_x, center_raw_y),
                    (center_x, center_raw_y - spacing),
                    (center_x, center_raw_y + spacing),
                    (center_x - spacing, center_raw_y),
                    (center_x + spacing, center_raw_y),
                ];
                for (x, raw_y) in positions {
                    let y = if s.gravity_dir < 0.0 { VH - raw_y } else { raw_y };
                    let Some(id) = s.coin_free.pop() else { break; };
                    s.coin_live.push(id.clone());
                    spawn_batch.push((id, x, y, array_phase_frame.min(coin_anim_frames - 1)));
                }
            } else if spawn_array {
                let half = (COIN_ARRAY_COUNT as f32 - 1.0) * 0.5;
                for i in 0..COIN_ARRAY_COUNT {
                    let x = spawned_start_x + i as f32 * COIN_ARRAY_SPACING;
                    let t = i as f32 - half;
                    let norm = if half > 0.0 { (t.abs() / half).clamp(0.0, 1.0) } else { 0.0 };
                    let arch = 1.0 - norm * norm;
                    let raw_y = center_raw_y - arch * COIN_CURVE_RISE;
                    let y = if s.gravity_dir < 0.0 { VH - raw_y } else { raw_y };
                    let Some(id) = s.coin_free.pop() else { break; };
                    s.coin_live.push(id.clone());
                    spawn_batch.push((id, x, y, array_phase_frame.min(coin_anim_frames - 1)));
                }
            } else {
                // No pattern this slot — advance rightmost and continue.
                s.coin_rightmost = desired_start_x;
                batches += 1;
                drop(s);
                s = st.lock().unwrap();
                continue;
            }
        }

        if spawn_batch.is_empty() { break; }

        // Keep the pattern clear of the grab nodes: a coin sitting on a node
        // reads as part of it, and catching one meant grabbing the other.
        // Lift the whole pattern (away from the floor) until it is clear.
        {
            let hooks: Vec<(f32, f32)> = s.live_hooks.iter()
                .filter_map(|h| c.get_game_object(h))
                .map(|o| (o.position.0 + HOOK_R, o.position.1 + HOOK_R))
                .collect();
            let up = if s.gravity_dir < 0.0 { 1.0 } else { -1.0 };
            for _ in 0..6 {
                let worst = spawn_batch.iter().flat_map(|(_, x, y, _)| hooks.iter().map(move |(hx, hy)| {
                    let (dx, dy) = (x - hx, y - hy);
                    (dx * dx + dy * dy).sqrt()
                })).fold(f32::INFINITY, f32::min);
                if worst >= COIN_NODE_CLEARANCE { break; }
                let lift = COIN_NODE_CLEARANCE - worst + 20.0;
                for b in spawn_batch.iter_mut() { b.2 += up * lift; }
            }
        }

        s.coin_rightmost = if spawn_grid {
            spawned_start_x + (COIN_GRID_COLS as f32 - 1.0) * COIN_GRID_SPACING_X
        } else if spawn_diamond {
            spawned_start_x + 4.0 * COIN_DIAMOND_SPACING
        } else if spawn_cross {
            spawned_start_x + 2.0 * COIN_CROSS_SPACING
        } else {
            spawned_start_x + (COIN_ARRAY_COUNT as f32 - 1.0) * COIN_ARRAY_SPACING
        };
        batches += 1;
        drop(s);

        for (id, cx, cy, phase) in &spawn_batch {
            if let Some(obj) = c.get_game_object_mut(id) {
                obj.position = (*cx - COIN_R, *cy - COIN_R);
                obj.visible = true;
                obj.set_image(coin_spawn_image.clone());
                if let Some(anim) = coin_spawn_anim {
                    if obj.animated_sprite.is_none() {
                        obj.set_animation(anim.clone());
                    }
                    if let Some(a) = obj.animated_sprite.as_mut() {
                        a.set_frame(*phase);
                    }
                }
            }
        }

        s = st.lock().unwrap();
    }
}

// ── Flips ─────────────────────────────────────────────────────────────────────

fn spawn_flips(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < FLIPS_SPAWN_BUDGET_PER_TICK
        && s.flip_rightmost < s.px + GEN_AHEAD
        && !s.flip_free.is_empty()
    {
        let gap = lcg_range(&mut s.seed, FLIP_GAP_MIN, FLIP_GAP_MAX);
        let x = (s.flip_rightmost + gap).max(s.score_x2_rightmost + 3000.0).max(s.zero_g_rightmost + 3000.0);
        let raw_y = lcg_range(&mut s.seed, -750.0, 850.0);
        let y = if s.gravity_dir < 0.0 { VH - raw_y - FLIP_H } else { raw_y };
        let Some(id) = s.flip_free.pop() else { break; };
        s.flip_live.push(id.clone()); s.flip_rightmost = x; spawned += 1;
        let anim_ticks = spawn_anim_ticks_for_speed(s.vx, player_max_momentum(&*s));
        let start_rot = lcg_range(&mut s.seed, -60.0, 60.0);
        s.spawn_animations.push(SpawnAnim { id: id.clone(), target_x: x, target_y: y, start_y: y - SPAWN_ANIM_DROP, start_rot, target_rot: 0.0, elapsed: 0, total: anim_ticks, restore_platform: false, started: false, restore_rotation_momentum: 0.0 });
        drop(s);
        if let Some(obj) = c.get_game_object_mut(&id) { obj.position = (x, y - SPAWN_ANIM_DROP); obj.visible = false; }
        s = st.lock().unwrap();
    }
}

fn spawn_score_x2(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < 1
        && s.score_x2_rightmost < s.px + GEN_AHEAD
        && !s.score_x2_free.is_empty()
    {
        let gap = lcg_range(&mut s.seed, SCORE_X2_GAP_MIN, SCORE_X2_GAP_MAX);
        let x = (s.score_x2_rightmost + gap).max(s.flip_rightmost + 3000.0).max(s.zero_g_rightmost + 3000.0);
        let raw_y = lcg_range(&mut s.seed, -750.0, 850.0);
        let y = if s.gravity_dir < 0.0 { VH - raw_y - SCORE_X2_H } else { raw_y };
        let Some(id) = s.score_x2_free.pop() else { break; };
        s.score_x2_live.push(id.clone()); s.score_x2_rightmost = x; spawned += 1;
        let anim_ticks = spawn_anim_ticks_for_speed(s.vx, player_max_momentum(&*s));
        let start_rot = lcg_range(&mut s.seed, -60.0, 60.0);
        s.spawn_animations.push(SpawnAnim { id: id.clone(), target_x: x, target_y: y, start_y: y - SPAWN_ANIM_DROP, start_rot, target_rot: 0.0, elapsed: 0, total: anim_ticks, restore_platform: false, started: false, restore_rotation_momentum: 0.0 });
        drop(s);
        if let Some(obj) = c.get_game_object_mut(&id) { obj.position = (x, y - SPAWN_ANIM_DROP); obj.visible = false; }
        s = st.lock().unwrap();
    }
}

fn spawn_zero_g(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < ZERO_G_SPAWN_BUDGET_PER_TICK
        && s.zero_g_rightmost < s.px + GEN_AHEAD
        && !s.zero_g_free.is_empty()
    {
        let gap = lcg_range(&mut s.seed, ZERO_G_GAP_MIN, ZERO_G_GAP_MAX);
        let x = (s.zero_g_rightmost + gap).max(s.flip_rightmost + 3000.0).max(s.score_x2_rightmost + 3000.0);
        let raw_y = lcg_range(&mut s.seed, -750.0, 850.0);
        let y = if s.gravity_dir < 0.0 { VH - raw_y - ZERO_G_H } else { raw_y };
        let Some(id) = s.zero_g_free.pop() else { break; };
        s.zero_g_live.push(id.clone()); s.zero_g_rightmost = x; spawned += 1;
        let anim_ticks = spawn_anim_ticks_for_speed(s.vx, player_max_momentum(&*s));
        let start_rot = lcg_range(&mut s.seed, -60.0, 60.0);
        s.spawn_animations.push(SpawnAnim { id: id.clone(), target_x: x, target_y: y, start_y: y - SPAWN_ANIM_DROP, start_rot, target_rot: 0.0, elapsed: 0, total: anim_ticks, restore_platform: false, started: false, restore_rotation_momentum: 0.0 });
        drop(s);
        if let Some(obj) = c.get_game_object_mut(&id) { obj.position = (x, y - SPAWN_ANIM_DROP); obj.visible = false; }
        s = st.lock().unwrap();
    }
}

// ── Gates ─────────────────────────────────────────────────────────────────────

fn spawn_gates(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < GATES_SPAWN_BUDGET_PER_TICK
        && GATES_ENABLED
        && s.gate_rightmost < s.px + GEN_AHEAD
        && !s.gate_free.is_empty()
    {
        let gap = lcg_range(&mut s.seed, GATE_GAP_MIN, GATE_GAP_MAX);
        let base_x = s.gate_rightmost + gap.max(GATE_MIN_CLUSTER_SEPARATION);
        let gaps_in_cluster = 2 + ((lcg(&mut s.seed) * 3.0) as usize);
        let cluster_spacing = GATE_MIN_CLUSTER_SEPARATION;
        let mut batch: Vec<(String, String, f32, Option<(String, f32, f32)>)> = Vec::new();

        for i in 0..gaps_in_cluster {
            let Some(gid) = s.gate_free.pop() else { break; };
            let gate_x = base_x + i as f32 * cluster_spacing;
            s.gate_live.push(gid.clone());
            let top_id = format!("{gid}_top");
            let bot_id = format!("{gid}_bot");

            let hook_spawn = if let Some(hook_id) = s.pool_free.pop() {
                let mut hx = gate_x - 450.0;
                for spinner_name in &s.spinner_live {
                    if let Some(so) = c.get_game_object(spinner_name) {
                        let scx = so.position.0 + SPINNER_W * 0.5;
                        let dx = hx - scx;
                        if dx.abs() < HOOK_SPINNER_MIN_X_GAP {
                            let dir = if dx >= 0.0 { 1.0 } else { -1.0 };
                            hx += dir * HOOK_SPINNER_PUSH_X;
                        }
                    }
                }
                let hy = 650.0;
                // Gate hooks are inserted out of sequence at the gate's own X,
                // so the last node in the hop chain is not their predecessor.
                // Centre the search on the base instead: this node is an EXTRA
                // option beside the chain, never a link the player must make.
                if let Some((safe_hx, safe_hy)) =
                    find_safe_hook_position(c, &s, hx, hy, hx - HOP_REACH_X * 0.5, hy)
                {
                    s.live_hooks.push(hook_id.clone());
                    Some((hook_id, safe_hx, safe_hy))
                } else {
                    s.pool_free.push(hook_id);
                    None
                }
            } else {
                None
            };

            batch.push((top_id, bot_id, gate_x, hook_spawn));
        }

        if batch.is_empty() { break; }

        let last_x = batch.last().map(|(_, _, x, _)| *x).unwrap_or(base_x);
        s.gate_rightmost = last_x;
        spawned += 1;
        let spinner_ids = s.spinner_live.clone();
        let zone_idx = zone_index_for_distance(s.distance);
        drop(s);

        for (top_id, bot_id, gate_x, hook_spawn) in &batch {
            if let Some(obj) = c.get_game_object_mut(top_id) {
                obj.position = (*gate_x, -GATE_VERTICAL_OVERFLOW);
                obj.size = (GATE_W, GATE_TOP_SEG_H);
                obj.visible = true;
            }
            if let Some(obj) = c.get_game_object_mut(bot_id) {
                obj.position = (*gate_x, GATE_TOP_BASE_H + GATE_GAP_H);
                obj.size = (GATE_W, GATE_BOT_SEG_H);
                obj.visible = true;
            }
            for sid in &spinner_ids {
                if let Some(sp) = c.get_game_object_mut(sid) {
                    let overlaps = sp.position.0 + SPINNER_W > *gate_x - 80.0
                        && sp.position.0 < *gate_x + GATE_W + 80.0;
                    if overlaps {
                        sp.position.0 = *gate_x + GATE_W + 240.0;
                    }
                }
            }
            if let Some((hook_id, hx, hy)) = hook_spawn {
                let asteroid_mode = c.get_bool("asteroid_hooks_on");
                if let Some(obj) = c.get_game_object_mut(hook_id) {
                    obj.size = (HOOK_R * 2.0, HOOK_R * 2.0);
                    if asteroid_mode {
                        obj.position = (*hx - HOOK_R, *hy - HOOK_R);
                        obj.set_animation(hook_artifact_anim());
                        obj.gravity = 0.0;
                        obj.momentum = (0.0, 0.0);
                        obj.rotation_momentum = 0.0;
                        obj.collision_mode = CollisionMode::NonPlatform;
                    } else {
                        let (r, g, b) = hook_base_for_obj(obj, zone_idx);
                        obj.position = (*hx - HOOK_R, *hy - HOOK_R);
                        obj.set_image(hook_img(r, g, b));
                    }
                    obj.visible = true;
                }
            }
        }

        s = st.lock().unwrap();
    }
}

// ── Gravity wells ─────────────────────────────────────────────────────────────

fn spawn_gravity_wells(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    // Wells join the run at minute 12 and are governed by the introduction
    // curve alone.
    //
    // They used to ALSO require zone 2, which was a proxy for difficulty back
    // when the zone index was the difficulty system. It is not any more —
    // `hazards.rs` owns introduction and `difficulty.rs` owns intensity, and
    // zones are now purely a backdrop that cycles every four minutes. Keeping
    // both meant two systems gating the same thing: wells could only appear in
    // a four-minute window once every twelve, on top of an already-rare
    // introduction multiplier, so they were effectively absent.
    //
    // Before their introduction the cursor rides along with the player, so the
    // first wells appear AHEAD of them rather than being backfilled.
    if !hazards::hazard_active(s.distance, Hazard::GravityWell) {
        if s.gwell_rightmost < s.px { s.gwell_rightmost = s.px; }
        return;
    }
    let mut spawned = 0usize;
    while spawned < GWELL_SPAWN_BUDGET
        && s.gwell_rightmost < s.px + GEN_AHEAD
        && !s.gwell_free.is_empty()
    {
        let (glo, ghi) = hazards::hazard_gap_range(
            s.distance, Hazard::GravityWell, GWELL_GAP_MIN, GWELL_GAP_MAX, 2.6, 0.60);
        let gap = lcg_range(&mut s.seed, glo, ghi);
        let x = s.gwell_rightmost + gap;

        // Dual Y-band: 0–500 (top) or 1000–1500 (bottom).
        let y = if lcg(&mut s.seed) < 0.5 {
            lcg_range(&mut s.seed, 0.0, 500.0)
        } else {
            lcg_range(&mut s.seed, 1000.0, 1500.0)
        };
        // Wells also grow: the first ones are small enough to swing past, the
        // last ones cover a chunk of the lane.
        let size_k = hazards::hazard_ramp(s.distance, Hazard::GravityWell, 0.62, 1.15);
        let radius = lcg_range(&mut s.seed, GWELL_RADIUS_MIN, GWELL_RADIUS_MAX) * size_k;
        let strength = lcg_range(&mut s.seed, GWELL_STRENGTH_MIN, GWELL_STRENGTH_MAX);
        let visual_scale = lcg_range(&mut s.seed, GWELL_VISUAL_SCALE_MIN, GWELL_VISUAL_SCALE_MAX);
        let visual_r = PLAYER_R * visual_scale;

        let Some(id) = s.gwell_free.pop() else { break; };
        s.gwell_live.push(id.clone());
        s.gwell_rightmost = x;
        s.gwell_timers.push((id.clone(), GWELL_ON_TICKS, true)); // starts active
        spawned += 1;
        let anim_ticks = spawn_anim_ticks_for_speed(s.vx, player_max_momentum(&*s));
        let start_rot = lcg_range(&mut s.seed, -90.0, 90.0);
        s.spawn_animations.push(SpawnAnim {
            id: id.clone(),
            target_x: x - visual_r, target_y: y - visual_r,
            start_y: y - visual_r - SPAWN_ANIM_DROP,
            start_rot, target_rot: 0.0,
            elapsed: 0, total: anim_ticks,
            restore_platform: false, started: false,
            restore_rotation_momentum: 0.0,
        });
        drop(s);

        if let Some(obj) = c.get_game_object_mut(&id) {
            let d = visual_r * 2.0;
            obj.position = (x - visual_r, y - visual_r - SPAWN_ANIM_DROP);
            obj.size = (d, d);
            obj.visible = false;
            obj.planet_radius = Some(radius);
            obj.gravity_strength = strength;
            // Set the gwellon animated sprite (cloned from pre-decoded template).
            obj.set_animation(gwellon_template());
        }

        s = st.lock().unwrap();
    }
}

// ── Turrets ───────────────────────────────────────────────────────────────────

fn spawn_turrets(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    // Turrets join the run at minute 19.
    if !hazards::hazard_active(s.distance, Hazard::Turret) {
        if s.turret_rightmost < s.px { s.turret_rightmost = s.px; }
        return;
    }
    // Turrets appear in all zones (phases 1/2/3 based on world X position).
    let mut spawned = 0usize;
    while spawned < TURRET_SPAWN_BUDGET
        && s.turret_rightmost < s.px + GEN_AHEAD
        && !s.turret_free.is_empty()
    {
        let (glo, ghi) = hazards::hazard_gap_range(
            s.distance, Hazard::Turret, TURRET_GAP_MIN, TURRET_GAP_MAX, 2.4, 0.55);
        let gap = lcg_range(&mut s.seed, glo, ghi);
        let x = s.turret_rightmost + gap;
        // Spawn 200y above the last hook position (clamped to screen bounds).
        let y = (s.last_hook_y - 200.0).clamp(50.0, VH - 50.0);
        let Some(id) = s.turret_free.pop() else { break; };
        s.turret_live.push(id.clone());
        s.turret_rightmost = x;
        let first_shot = hazards::turret_shoot_interval(s.distance, TURRET_SHOOT_INTERVAL_FAST);
        s.turret_timers.push((id.clone(), first_shot));
        spawned += 1;
        let anim_ticks = spawn_anim_ticks_for_speed(s.vx, player_max_momentum(&*s));
        let start_rot = lcg_range(&mut s.seed, -90.0, 90.0);
        let half = TURRET_FULL_SIZE * 0.5;
        s.spawn_animations.push(SpawnAnim {
            id: id.clone(),
            target_x: x - half, target_y: y - half,
            start_y: y - half - SPAWN_ANIM_DROP,
            start_rot, target_rot: 0.0,
            elapsed: 0, total: anim_ticks,
            restore_platform: false, started: false,
            restore_rotation_momentum: 0.0,
        });
        drop(s);

        if let Some(obj) = c.get_game_object_mut(&id) {
            let half = TURRET_FULL_SIZE * 0.5;
            let sprite = turret_img(
                TURRET_R as u32,
                TURRET_BARREL_LEN as u32,
                TURRET_BARREL_W as u32,
                C_TURRET_BODY,
                C_TURRET_BARREL,
            );
            obj.position = (x - half, y - half - SPAWN_ANIM_DROP);
            obj.size = (TURRET_FULL_SIZE, TURRET_FULL_SIZE);
            obj.visible = false;
            obj.layer = 2;
            obj.set_image(Image { recolor: None, shape: ShapeType::Rectangle(0.0, (TURRET_FULL_SIZE, TURRET_FULL_SIZE), 0.0), image: sprite.into(), color: None });
        }

        s = st.lock().unwrap();
    }
}

// ── Rocket pads ───────────────────────────────────────────────────────────────
// Very rare: only spawn one if the RNG roll passes ROCKET_PAD_SPAWN_CHANCE,
// so they feel special. Rocket pads do NOT spawn while inside space mode.

fn spawn_rocket_pads(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    // Boss Rush is a timed mode; a bonus area of uncontrolled length has no
    // place in it.
    if !crate::mode::current_mode(c).allows_space_zone() { return; }
    let mut s = st.lock().unwrap();
    if s.in_space_mode { return; }

    let mut spawned = 0usize;
    while spawned < 1
        && s.rocket_pad_rightmost < s.px + GEN_AHEAD
        && !s.rocket_pad_free.is_empty()
    {
        let gap = lcg_range(&mut s.seed, ROCKET_PAD_GAP_MIN, ROCKET_PAD_GAP_MAX);
        let x = s.rocket_pad_rightmost + gap;
        let raw_y = lcg_range(&mut s.seed, VH * 0.42, VH - ROCKET_PAD_H - 60.0);
        let y = if s.gravity_dir < 0.0 { VH - raw_y - ROCKET_PAD_H } else { raw_y };
        // Advance the rightmost regardless of spawn so the window keeps moving
        s.rocket_pad_rightmost = x;

        if lcg(&mut s.seed) < ROCKET_PAD_SPAWN_CHANCE {
            let Some(id) = s.rocket_pad_free.pop() else { break; };
            s.rocket_pad_live.push(id.clone());
            spawned += 1;
            drop(s);

            if let Some(obj) = c.get_game_object_mut(&id) {
                obj.position = (x, y);
                obj.visible = true;
                obj.layer = 2;
            }

            s = st.lock().unwrap();
        }
    }
}

fn spawn_main_asteroids(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    if s.in_space_mode { return; }

    let mut spawned = 0usize;
    while spawned < SPACE_ASTEROID_SPAWN_BUDGET
        && !s.space_asteroid_free.is_empty()
        && s.space_asteroid_rightmost < s.px + GEN_AHEAD
    {
        // High asteroids are a SUPPORT: plenty of them early, there to be swung
        // from when a pad throws the player above the node band, thinning to a
        // floor rather than disappearing.
        let (alo, ahi) = hazards::support_gap_range(
            s.distance, Support::HighAsteroid, SPACE_ASTEROID_GAP_MIN, SPACE_ASTEROID_GAP_MAX);
        let gap = lcg_range(&mut s.seed, alo, ahi);
        let x = s.space_asteroid_rightmost + gap;
        let size = lcg_range(&mut s.seed, SPACE_ASTEROID_SIZE_MIN, SPACE_ASTEROID_SIZE_MAX);

        // From minute 28 a growing share of them are placed IN the grab-node
        // band instead of high above it, where they compete for tether
        // attention and sometimes block a line the player wanted.
        let drift_share = hazards::drift_asteroid_share(s.distance);
        let in_play_area = lcg(&mut s.seed) < drift_share;

        // Blend Y range by size: small → near hook zone, large → high up (visible zoomed out).
        let size_t = (size - SPACE_ASTEROID_SIZE_MIN)
            / (SPACE_ASTEROID_SIZE_MAX - SPACE_ASTEROID_SIZE_MIN);
        let y = if in_play_area {
            lcg_range(&mut s.seed, HOOK_Y_MIN - 200.0, HOOK_Y_MAX + 200.0)
        } else {
            let y_min = SPACE_ASTEROID_Y_NEAR_MIN
                + (SPACE_ASTEROID_Y_FAR_MIN - SPACE_ASTEROID_Y_NEAR_MIN) * size_t;
            let y_max = SPACE_ASTEROID_Y_NEAR_MAX
                + (SPACE_ASTEROID_Y_FAR_MAX - SPACE_ASTEROID_Y_NEAR_MAX) * size_t;
            lcg_range(&mut s.seed, y_min, y_max)
        };

        // Slightly stronger spin than before so rotation reads clearly in play.
        let spin_mag = lcg_range(&mut s.seed, 0.45, 0.95);
        let spin = if lcg(&mut s.seed) < 0.5 { -spin_mag } else { spin_mag };

        let Some(id) = s.space_asteroid_free.pop() else { break; };
        s.space_asteroid_live.push(id.clone());
        s.space_asteroid_rightmost = x;
        spawned += 1;
        let drift = if in_play_area {
            // Faster than the background ones, so a drifter reads as something
            // moving through the lane rather than part of the backdrop.
            lcg_range(&mut s.seed, 3.0, 6.5)
        } else {
            lcg_range(&mut s.seed, 1.2, 3.5)
        };
        let gravity_dir = s.gravity_dir;
        drop(s);

        // When gravity is flipped, mirror position below screen instead of above.
        let obj_y = if gravity_dir < 0.0 { VH - y } else { y };
        if let Some(obj) = c.get_game_object_mut(&id) {
            obj.position = (x - size * 0.5, obj_y - size * 0.5);
            obj.size = (size, size);
            obj.visible = true;
            obj.rotation_momentum = spin;
            obj.momentum = (-drift, 0.0);
            obj.gravity = 0.0;
            // Quadratic density curve: small asteroids barely move, large are very heavy.
            let density = 0.08 + size_t * size_t * 16.0;
            obj.material.density = density;
            // Tighter circle collider to closely match the visible sprite shape.
            let hit_r = size * 0.38;
            obj.collision_mode = CollisionMode::Solid(CollisionShape::Circle { radius: hit_r });
            obj.is_platform = false;
            obj.collision_layer = ASTEROID_COLLISION_LAYER;
            obj.collision_mask  = ASTEROID_COLLISION_LAYER | PLAYER_COLLISION_LAYER;
            // Tetherable. Asteroids high above the band exist to be swung from
            // when the player is launched out of it; the ones drifting through
            // the band are the same object used against them, which is what
            // makes them compete for tether attention rather than just block.
            obj.tags.retain(|t| t != "hook" && t != ASTEROID_DRIFT_TAG);
            obj.tags.push("hook".into());
            if in_play_area {
                obj.tags.push(ASTEROID_DRIFT_TAG.into());
            }
            obj.update_image_shape();
            if let Some(a) = obj.animated_sprite.as_mut() {
                let frames = a.frame_count().max(1);
                let phase = ((x * 0.003).abs() as usize) % frames;
                a.set_frame(phase);
            }
        }

        s = st.lock().unwrap();
    }
}

