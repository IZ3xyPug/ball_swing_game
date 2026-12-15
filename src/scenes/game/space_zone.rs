// ── scenes/game/space_zone.rs ─────────────────────────────────────────────────
// Space zone: camera control, oxygen, planet gravity, spawning/culling,
// entry/exit transitions, welcome text, and coin collection for the space zone.
//
// Camera strategy
// ────────────────
// The world is `VH` tall with the normal game in y = 0..VH. Space objects are
// at negative y (above the screen). The Quartz camera clamps `position.1 >= 0`
// inside `lerp_toward`, so we disable that by setting `cam.zoom_anchor = Some(…)`.
// This file then manually lerps `cam.position.1` each tick to follow the player
// into negative-y territory. On space exit the anchor is cleared and normal
// follow behaviour resumes.

use quartz::*;
use quartz::plugin::grapple::GrappleCommand;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::constants::*;
use crate::images::*;
use crate::state::*;
use super::helpers::*;

fn sv(c: &mut Canvas, name: &str, v: bool) {
    if let Some(obj) = c.get_game_object_mut(name) { obj.visible = v; }
}

/// Ensure a space hook has its asteroid GIF animation applied. Pool objects are
/// created with no image and get their GIF lazily, so any hook that is placed
/// (entry stasis, planet/gwell neighbours) must set it or it renders invisible.
fn ensure_hook_anim(obj: &mut GameObject) {
    if obj.animated_sprite.is_none() {
        if let Some(anim) = super::bootstrap::hook_asteroid_anim_for_spawn() {
            obj.set_animation(anim);
        }
    }
}

static BLACKHOLE1_TEMPLATE: OnceLock<AnimatedSprite> = OnceLock::new();
static WORMHOLE2_TEMPLATE:  OnceLock<AnimatedSprite> = OnceLock::new();
static GWELLOFF_TEMPLATE:   OnceLock<AnimatedSprite> = OnceLock::new();

/// A clear sprite for an object whose look is the `Effect::Portal` shader
/// (an active black hole, the boss threshold marker); `tick_vortex_fx`
/// draws it. An animation is still set so it replaces whatever gif the
/// object showed before (the gwell-off ring, the teleport wormhole).
pub fn vortex_template() -> AnimatedSprite {
    BLACKHOLE1_TEMPLATE.get_or_init(|| {
        AnimatedSprite::from_frames(vec![image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0]))], (256.0, 256.0), BLACKHOLE_FPS)
    }).clone()
}

/// The shader vortices, every frame: the boss threshold marker as the boss
/// portal, and each active black hole (gravity on, not mid-teleport) as a
/// black hole. Anything else has its effect cleared, so a pooled black hole
/// never carries one into its next use.
pub fn tick_vortex_fx(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let t = (c.get_i32("vortex_fx_t") + 1) % (3600 * 60);
    c.set_var("vortex_fx_t", t);
    let secs = t as f32 / 60.0;
    // Read in place under the lock: this runs every frame in every scene.
    let actives: [bool; SPACE_BLACKHOLE_POOL_SIZE] = {
        let state = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        std::array::from_fn(|i| {
            let id = pooled_name!("space_bh_", SPACE_BLACKHOLE_POOL_SIZE, i);
            state.space_blackhole_live.iter().any(|live| *live == *id)
                && !state.space_bh_teleport_fx.iter().any(|(marked, _, _)| *marked == *id)
                && state.space_gwell_timers.iter().any(|(tid, _, on)| *tid == *id && *on)
        })
    };
    for (i, active) in actives.into_iter().enumerate() {
        let id = pooled_name!("space_bh_", SPACE_BLACKHOLE_POOL_SIZE, i);
        match c.get_game_object(&id).filter(|o| o.visible && active).map(|o| o.size) {
            // Each its own phase, so neighbours do not turn in step.
            Some(size) => { crate::graphics::Quality::attach_soft_effect(c, &id, &Effect::Portal { style: 1, time: secs + i as f32 * 3.7, intensity: 1.0 }, EffectColor::WHITE, size); }
            None => c.clear_effect(&id),
        }
    }
    const MARKER: &str = "boss_threshold_marker";
    match c.get_game_object(MARKER).filter(|o| o.visible).map(|o| o.size) {
        Some(size) => { crate::graphics::Quality::attach_soft_effect(c, MARKER, &Effect::Portal { style: 0, time: secs, intensity: 1.0 }, EffectColor::WHITE, size); }
        None => c.clear_effect(MARKER),
    }
}
/// A clone of the wormhole gif animation (used for boss-arena warps too).
pub fn wormhole2_template() -> AnimatedSprite {
    WORMHOLE2_TEMPLATE.get_or_init(|| {
        AnimatedSprite::new(include_bytes!("../../../assets/wormhole2.gif"), (256.0, 256.0), 12.0)
            .expect("wormhole2.gif decode")
    }).clone()
}
fn gwelloff_template() -> AnimatedSprite {
    GWELLOFF_TEMPLATE.get_or_init(|| {
        AnimatedSprite::new(include_bytes!("../../../assets/gwelloff.gif"), (256.0, 256.0), GWELL_FPS)
            .expect("gwelloff.gif decode")
    }).clone()
}

const SPACE_COIN_KIND_CAT: u8 = 0;
const SPACE_COIN_KIND_CAT_BLUE: u8 = 1;
const SPACE_COIN_KIND_CAT_RED: u8 = 2;


fn cached_space_coin_anim(kind: u8, radius: f32) -> Option<AnimatedSprite> {
    static CACHE: OnceLock<Mutex<HashMap<(u8, u32), Option<AnimatedSprite>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));

    let d = (radius * 2.0).max(2.0).round() as u32;
    let key = (kind, d);

    {
        let guard = cache.lock().unwrap();
        if let Some(existing) = guard.get(&key) {
            return existing.clone();
        }
    }

    let built = AnimatedSprite::new(include_bytes!("../../../assets/catcoingold.gif"), (d as f32, d as f32), SPACE_COIN_ANIM_FPS).ok();
    cache.lock().unwrap().insert(key, built.clone());
    built
}

pub fn prewarm_space_coin_decode() {
    let _ = cached_space_coin_anim(SPACE_COIN_KIND_CAT, SPACE_COIN_R);
    let _ = cached_space_coin_anim(SPACE_COIN_KIND_CAT_BLUE, SPACE_RED_COIN_R);
    let _ = cached_space_coin_anim(SPACE_COIN_KIND_CAT_RED, SPACE_RED_COIN_R);
}

fn solar_kill_y(s: &State) -> f32 {
    let surface_ratio = s.solar_surface_ratio.clamp(0.0, 1.0);
    SPACE_UPPER_LIMIT_Y + SPACE_SOLAR_H * surface_ratio
}

#[inline]
fn blackhole_visual_r(core_r: f32) -> f32 {
    core_r * SPACE_BLACKHOLE_VISUAL_RADIUS_MULT
}

#[inline]
fn blackhole_influence_r(core_r: f32) -> f32 {
    core_r * SPACE_BLACKHOLE_INFLUENCE_RADIUS_MULT
}

fn reset_coin_anim_frame(obj: &mut GameObject, frame: usize) {
    if let Some(anim) = obj.animated_sprite.as_mut() {
        let max_frame = anim.frame_count().saturating_sub(1);
        anim.set_frame(frame.min(max_frame));
    }
}

fn score_for_space_coin_obj(obj: &GameObject) -> u32 {
    if obj.tags.iter().any(|t| t == "space_catcoin_red") {
        SPACE_CATCOIN_RED_SCORE
    } else if obj.tags.iter().any(|t| t == "space_catcoin_blue") {
        SPACE_CATCOIN_BLUE_SCORE
    } else {
        SPACE_CATCOIN_SCORE
    }
}

fn queue_solar_decode_if_needed(st: &Arc<Mutex<State>>) {
    let should_queue = {
        let s = st.lock().unwrap();
        !s.solar_anim_loaded && s.solar_anim_pending.is_none()
    };
    if !should_queue {
        return;
    }

    let pending = Arc::new(Mutex::new(None::<AnimatedSprite>));
    st.lock().unwrap().solar_anim_pending = Some(Arc::clone(&pending));
    let st_for_decode = Arc::clone(st);
    // A thread natively; on the web, a frame per step between ticks.
    crate::web_steps::WebSteps::run("solar_decode", move || {
        let solar_bytes: &'static [u8] = include_bytes!("../../../assets/corona_v5.gif");
        // Decode at 1/8 resolution — GPU upscales to full size at display time.
        // 4× fewer pixels per frame vs 1/4, so this completes well before space entry.
        let mut decode = super::solar_decode::SolarDecode::new(solar_bytes, (VW / 8.0, SPACE_SOLAR_H / 8.0));
        move || {
            let finished = match decode.as_mut().map(super::solar_decode::SolarDecode::step) {
                Some(Ok(false)) => return false,
                Some(Ok(true)) => decode.take().map(|done| done.finish(SOLAR_ANIM_FPS, SOLAR_SURFACE_RATIO_DEFAULT)),
                Some(Err(error)) => Some(Err(error)),
                None => None,
            };
            let mut state = st_for_decode.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(Ok(solar)) = finished {
                *pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(solar.sprite);
                state.solar_surface_ratio = solar.surface_ratio;
            } else {
                // Decode failed: clear pending so later ticks/re-entries can retry.
                state.solar_anim_pending = None;
            }
            true
        }
    });
}

pub fn prewarm_solar_decode(st: &Arc<Mutex<State>>) {
    queue_solar_decode_if_needed(st);
}

// ── Public entry point ────────────────────────────────────────────────────────

/// Called every tick from the main on_update closure.
pub fn tick_space_zone(c: &mut Canvas, st: &Arc<Mutex<State>>, frame: u32) {
    let in_space = st.lock().unwrap().in_space_mode;

    // ── Pre-entry: player was launched by a rocket pad ────────────────────────
    if !in_space {
        let (py, vy, launch_active) = {
            let s = st.lock().unwrap();
            (s.py, s.vy, s.space_launch_active)
        };

        if launch_active {
            // If player reversed (fell back below screen top), cancel the launch
            if vy > 8.0 && py > VH * 0.5 {
                st.lock().unwrap().space_launch_active = false;
                if let Some(cam) = c.camera_mut() { cam.zoom_anchor = None; }
                return;
            }
            // Pre-warm solar gif decode the moment the rocket fires — gives the
            // full ascent time (several seconds) for the thread to finish before
            // the player arrives near the solar ceiling.
            queue_solar_decode_if_needed(st);
            // Allow camera to track above y=0 (normally clamped by lerp_toward)
            if let Some(cam) = c.camera_mut() {
                if cam.zoom_anchor.is_none() {
                    cam.zoom_anchor = Some((0.0, 0.0));
                }
            }
            // Scene change: player has risen far enough above the normal game world
            if py < SPACE_ENTRY_Y {
                enter_space(c, st);
            }
        }
        return;
    }

    // ── Inside space zone ────────────────────────────────────────────────────
    // In space there is no pendulum: zero downward gravity while hooked so the
    // player swings at a constant rate. Restore space gravity when unhooked.
    {
        let (hooked, gdir) = { let s = st.lock().unwrap(); (s.hooked, s.gravity_dir) };
        if hooked {
            c.run(Action::PluginCall { name: "grapple".into(), payload: std::sync::Arc::new(GrappleCommand::SetDamping { target: Target::ByName("player".into()), value: 0.0 }) });
            if let Some(obj) = c.get_game_object_mut("player") {
                obj.gravity = 0.0;                    // no pendulum: constant-rate swing
                obj.gravity_target = None;            // no planet pull while on rope
                obj.gravity_all_sources = false;      // disable ALL gravity sources while swinging
            }
        } else {
            if let Some(obj) = c.get_game_object_mut("player") {
                obj.gravity = GRAVITY * SPACE_GRAVITY_SCALE * gdir;
                obj.gravity_target = Some("space_planet".to_string()); // planet pull when free
                obj.gravity_all_sources = false;      // only tagged "space_planet" planets pull
            }
        }
    }

    // Keep solar animation/device state current before evaluating death.
    tick_solar_pending(c, st);
    tick_solar_screen_pos(c, st);

    // Near-surface orbit capture for space planets. Keeps the player circling
    // just above the surface instead of being pulled into repeated impacts.
    OrbitCapture::tick(c, st);

    // ── Solar ceiling kill zone ───────────────────────────────────────────────
    let (py, kill_y) = {
        let s = st.lock().unwrap();
        (s.py, solar_kill_y(&s))
    };
    if py < kill_y {
        // Player has crossed the dense solar surface line — sun-death.
        c.set_var("died_to_sun", true);
        if let Some(cam) = c.camera_mut() {
            cam.flash_with(
                Color(255, 200, 50, 255),
                1.4,
                FlashMode::FadeOut,
                FlashEase::Smooth,
                1.0,
                0.3,
            );
        }
        exit_space(c, st, true); // forced: no exit stasis, no return
        return;
    }

    tick_space_camera(c, st);
    tick_space_oxygen(c, st);
    tick_space_gwells(c, st);
    tick_space_blackhole_teleport(c, st);
    tick_space_left_boundary_teleport(c, st);
    tick_space_right_boundary_teleport(c, st);
    tick_space_spawning(c, st, frame);
    tick_space_culling(c, st);
    spawn_space_oxygen_pickups(c, st);
    tick_space_oxygen_pickups(c, st);
    tick_space_coin_magnet(c, st);
    tick_space_coin_collect(c, st);
    tick_space_welcome_text(c, st);
    PlanetPulse::tick(c, st, frame);

    // Check return threshold: player drifted back below SPACE_RETURN_Y, or
    // oxygen out (extraction).
    let (py, extract) = {
        let s = st.lock().unwrap();
        (s.py, s.space_extract)
    };
    if py > SPACE_RETURN_Y || extract {
        exit_space(c, st, false);
    }
}

// ── Entry / Exit ─────────────────────────────────────────────────────────────

fn enter_space(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    crate::achievements::award_space_cadet(c);
    {
        let mut s = st.lock().unwrap();
        s.in_space_mode       = true;
        s.space_visited       = true;
        s.space_coins_collected = 0;
        s.space_launch_active  = false; // consumed — cannot re-enter without another pad
        s.space_settle_done    = false; // arm the momentum-zero trigger for this visit
        s.space_oxygen        = SPACE_OXYGEN_TICKS;
        s.space_welcome_ticks = SPACE_WELCOME_TICKS;
        s.space_return_delay  = 0;
        s.space_extract       = false;
        s.space_orbit_locked_planet.clear();
        s.space_orbit_speed = 0.0;

        // Seed space object rightmosts from current player x
        let px = s.px;
        s.space_planet_rightmost    = px - VW * 0.5;
        s.space_hook_rightmost      = px - VW * 0.5;
        s.space_coin_rightmost      = px - VW * 0.5;
        s.space_blackhole_rightmost = px - VW * 2.0;
        s.space_asteroid_rightmost  = px - VW * 0.5;
        s.space_oxygen_pickup_rightmost = px - VW * 0.5;

        // Freeze background scale for parallax starfield effect
        s.space_entry_bg_scale = 1.0; // will be refined below after drop
        s.space_entry_px = s.px; // freeze X for return teleport
        // Return any leftover spent coins from a prior visit to the free pool
        let _sc: Vec<String> = s.space_coin_spent.drain(..).collect();
        s.space_coin_free.extend(_sc);
        let _sbc: Vec<String> = s.space_blue_coin_spent.drain(..).collect();
        s.space_blue_coin_free.extend(_sbc);
        let _src: Vec<String> = s.space_red_coin_spent.drain(..).collect();
        s.space_red_coin_free.extend(_src);
        // Set near-zero gravity
        drop(s);
    }

    // Freeze the current bg scale and apply space gravity to player
    let bg_scale = c.get_var("bg_scale_current")
        .and_then(|v| if let Value::F32(f) = v { Some(f) } else if let Value::F64(f) = v { Some(f as f32) } else { None })
        .unwrap_or(1.0);
    {
        let mut s = st.lock().unwrap();
        s.space_entry_bg_scale = bg_scale;
        let gdir = s.gravity_dir;
        let hooked = s.hooked;
        drop(s);
        if let Some(obj) = c.get_game_object_mut("player") {
            if !hooked { obj.gravity = GRAVITY * SPACE_GRAVITY_SCALE * gdir; }
            // Enable engine planet-gravity attraction toward "space_planet"-tagged objects
            obj.gravity_target        = Some("space_planet".to_string());
            obj.gravity_influence_mult = 3.0;  // field bounded to 3× planet_radius
            obj.gravity_all_sources   = false; // only respond to space_planet gravity
        }
    }

    // Show solar ceiling. Prewarm started at game load; tick_solar_pending
    // attaches the animation the tick the background thread finishes.
    // If already decoded (common on revisit), it is visible immediately.
    if let Some(obj) = c.get_game_object_mut("solar_ceiling") {
        if obj.animated_sprite.is_none() {
            queue_solar_decode_if_needed(st);
        } else {
            obj.visible = true;
        }
    }

    // Camera: disable auto Y lerp by setting a dummy zoom_anchor
    if let Some(cam) = c.camera_mut() {
        // Store current camera Y in space state (will be updated each tick)
        cam.zoom_anchor   = Some((0.0, 0.0)); // disables Y lerp in lerp_toward
        cam.lerp_speed    = SPACE_CAM_LERP_IN;
        cam.smooth_zoom(SPACE_CAM_ZOOM_IN);
        cam.zoom_lerp_speed = 0.04;
    }

    // Store initial camera Y
    let cam_y = c.camera().map(|cam| cam.position.1).unwrap_or(0.0);
    st.lock().unwrap().space_cam_y = cam_y;

    // Entry flash: screen goes fully white IMMEDIATELY (FadeOut starts at peak).
    // The scene spawns while the screen is opaque; flash fades to reveal space.
    if let Some(cam) = c.camera_mut() {
        cam.flash_with(
            Color(220, 240, 255, 255), // full white-blue, immediately opaque
            1.6,                        // total fade duration after hold
            FlashMode::FadeOut,         // peak brightness on tick 0
            FlashEase::Smooth,
            1.0,
            0.35,                       // hold full brightness 0.35s — covers spawn lag
        );
    }

    sv(c, "space_welcome_text", true);
    sv(c, "dist_bar", false);
    crate::hud_pictures::OxygenGauge::show(c, Some(1.0));

    // Signal background module to switch to deep-space look
    c.set_var("in_space_mode", true);

    // ── Entry stasis: orbit a nearby hook before the player has control ───────
    // Pick a hook from the pool; place it just above entry, directly above player.
    let stasis_hook = {
        let mut s = st.lock().unwrap();
        s.space_hook_free.pop()
    };
    if let Some(hook_id) = stasis_hook {
        let (px, px_done) = {
            let s = st.lock().unwrap();
            (s.px, true)
        };
        // Place hook just above entry at a comfortable orbit depth
        let hx = px;
        let hy = SPACE_ENTRY_Y - STASIS_ORBIT_R * 2.5;

        if let Some(obj) = c.get_game_object_mut(&hook_id) {
            obj.position = (hx - HOOK_ARTIFACT_R, hy - HOOK_ARTIFACT_R);
            obj.size     = (HOOK_ARTIFACT_R * 2.0, HOOK_ARTIFACT_R * 2.0);
            obj.visible  = true;
            // Make the entry stasis hook visible immediately (pool objects have
            // no image until their GIF is applied).
            ensure_hook_anim(obj);
            if let Some(sprite) = &mut obj.animated_sprite { sprite.reset(); sprite.set_fps(0.001); }
        }

        {
            let mut s = st.lock().unwrap();
            s.space_hook_live.push(hook_id.clone());
            if s.space_hook_rightmost < hx { s.space_hook_rightmost = hx; }
            // Position player at orbit start (top of circle)
            s.px = hx;
            s.py = hy - STASIS_ORBIT_R;
            s.vx = 0.0;
            s.vy = 0.0;
            // Stasis state
            s.space_stasis_active   = true;
            s.space_stasis_hook_id  = hook_id.clone();
            s.space_stasis_is_entry = true;
            s.space_settle_done     = true; // prevent old settle from firing
            // Orbit center for build_scene orbit animation
            s.hook_x = hx;
            s.hook_y = hy;
        }

        if let Some(obj) = c.get_game_object_mut("player") {
            obj.position = (px - PLAYER_R, SPACE_ENTRY_Y - STASIS_ORBIT_R - PLAYER_R);
            obj.momentum = (0.0, 0.0);
            obj.gravity  = 0.0;
        }

        // Activate soft pause: game_paused + start_prompt_active (orbit animation)
        c.set_var("game_paused", true);
        c.set_var("start_prompt_active", true);
        c.set_var("start_orbit_ticks", 0i32);
        // Require a fresh deliberate hold to leave the entry stasis. A player
        // who swung up into space while holding the mouse must release and
        // press again, instead of the stasis auto-launching off the swing-hold
        // (which is what made holding the mouse "glitch" on space entry).
        c.set_var("mouse_left_held", false);
        c.set_var("start_hold_ticks", 0i32);
        let _ = px_done;

        // Update prompt text
        if let Ok(font) = Font::from_bytes(include_bytes!("../../../assets/font.ttf")) {
            let scale = c.base_scale();
            if let Some(obj) = c.get_game_object_mut("start_prompt_text") {
                obj.set_drawable(Box::new(crate::objects::ui_text_spec(
                    &format!("{} TO EXPLORE", super::touch_input::TouchInput::hold_words()),
                    &font,
                    52.0 * scale,
                    Color(235, 245, 255, 255),
                    2000.0 * scale,
                )));
                obj.visible = true;
            }
        }
    }
}

pub fn exit_space(c: &mut Canvas, st: &Arc<Mutex<State>>, forced: bool) {
    {
        let mut s = st.lock().unwrap();
        if !s.in_space_mode { return; }
        s.in_space_mode = false;
        s.space_stasis_active = false;
        s.space_gwell_timers.clear();
        s.space_orbit_locked_planet.clear();
        s.space_orbit_speed = 0.0;
    }

    sv(c, "solar_ceiling", false);

    // Hide all space objects and return them to pools
    cull_all_space_objects(c, st);
    sv(c, "space_welcome_text", false);
    sv(c, "dist_bar", true);
    crate::hud_pictures::OxygenGauge::show(c, None);

    // Restore camera: screen is fully covered by the exit flash — teleport everything
    // back to valid world-space values instantly. tick_zoom takes over next tick.
    if let Some(cam) = c.camera_mut() {
        cam.zoom_anchor     = None;              // re-enable lerp_toward Y clamping
        cam.position.1      = 0.0;              // snap from deep-negative space Y to world top
        cam.lerp_speed      = 0.10;
        cam.zoom_lerp_speed = ZOOM_OUT_LERP;
        cam.zoom            = 1.0 / ZOOM_MAX;   // start fully zoomed out (arc-peak look)
        cam.zoom_target     = 1.0 / ZOOM_MAX;   // tick_zoom lerps back as player falls
    }
    c.set_var("space_exit_zoom_reset", true);

    // Restore normal swing damping
    c.run(Action::PluginCall { name: "grapple".into(), payload: std::sync::Arc::new(GrappleCommand::SetDamping { target: Target::ByName("player".into()), value: 0.001 }) });

    // Restore normal gravity; clear space-planet attraction, snap X to entry position
    {
        let s = st.lock().unwrap();
        let gdir = s.gravity_dir;
        let hooked = s.hooked;
        let entry_px = s.space_entry_px;
        drop(s);
        if let Some(obj) = c.get_game_object_mut("player") {
            if !hooked { obj.gravity = GRAVITY * gdir; }
            obj.gravity_target        = None;
            obj.gravity_influence_mult = 3.0;
            obj.gravity_all_sources   = true; // restore normal game gravity-well behavior
            obj.position.0 = entry_px - PLAYER_R; // snap X to pre-space position
        }
        st.lock().unwrap().px = entry_px;
    }

    // Apply a strong downward push to send player back to normal zone
    {
        let mut s = st.lock().unwrap();
        if forced {
            s.vy += SPACE_RETURN_FORCE_VY;
        }
    }

    // Re-entry flash: immediately full red-orange while camera snaps and objects cull,
    // then fades to reveal normal zone. Player never sees the teleport.
    if let Some(cam) = c.camera_mut() {
        cam.flash_with(
            Color(255, 60, 20, 255),  // full hot red, immediately opaque
            1.8,                       // total fade duration after hold
            FlashMode::FadeOut,        // peak brightness on tick 0
            FlashEase::Smooth,
            1.0,
            0.4,                       // hold full 0.4s — covers cull lag + camera snap
        );
        cam.shake(40.0, 0.5);
    }

    c.set_var("in_space_mode", false);
    c.set_var("bg_force_refresh", true);

    // ── Exit stasis: orbit a hook in normal space before player resumes ───────
    // Only for voluntary returns (not forced oxygen/sun death).
    if !forced {
        // Use a hook from the normal pool placed in comfortable normal-world height.
        let exit_hook = {
            let mut s = st.lock().unwrap();
            s.pool_free.pop()
        };
        if let Some(hook_id) = exit_hook {
            let px = st.lock().unwrap().px;
            let hx = px;
            let hy = VH * 0.28; // well within normal play zone, near top third

            if let Some(obj) = c.get_game_object_mut(&hook_id) {
                obj.position = (hx - HOOK_ARTIFACT_R, hy - HOOK_ARTIFACT_R);
                obj.size     = (HOOK_ARTIFACT_R * 2.0, HOOK_ARTIFACT_R * 2.0);
                obj.visible  = true;
            }

            {
                let mut s = st.lock().unwrap();
                s.live_hooks.push(hook_id.clone());
                // Position player at orbit top
                s.px = hx;
                s.py = hy - STASIS_ORBIT_R;
                s.vx = 0.0;
                s.vy = 0.0;
                s.hooked = false;
                // Stasis state
                s.space_stasis_active   = true;
                s.space_stasis_hook_id  = hook_id.clone();
                s.space_stasis_is_entry = false;
                // Orbit center for build_scene orbit animation
                s.hook_x = hx;
                s.hook_y = hy;
            }

            if let Some(obj) = c.get_game_object_mut("player") {
                obj.position = (px - PLAYER_R, hy - STASIS_ORBIT_R - PLAYER_R);
                obj.momentum = (0.0, 0.0);
                obj.gravity  = 0.0;
            }
            sv(c, "rope", false);

            // Snap camera to normal zone, then activate stasis
            if let Some(cam) = c.camera_mut() {
                cam.zoom_anchor = Some((hx, hy));
                cam.zoom_lerp_speed = 0.06;
                cam.smooth_zoom(1.30);
            }

            c.set_var("game_paused", true);
            c.set_var("start_prompt_active", true);
            c.set_var("start_orbit_ticks", 0i32);
            // Require a fresh deliberate hold to resume (see entry stasis).
            c.set_var("mouse_left_held", false);
            c.set_var("start_hold_ticks", 0i32);

            if let Ok(font) = Font::from_bytes(include_bytes!("../../../assets/font.ttf")) {
                let scale = c.base_scale();
                if let Some(obj) = c.get_game_object_mut("start_prompt_text") {
                    obj.set_drawable(Box::new(crate::objects::ui_text_spec(
                        &format!("{} TO CONTINUE", super::touch_input::TouchInput::hold_words()),
                        &font,
                        52.0 * scale,
                        Color(235, 245, 255, 255),
                        2000.0 * scale,
                    )));
                    obj.visible = true;
                }
            }
        }
    }
}

// ── Camera ────────────────────────────────────────────────────────────────────

/// Poll the solar ceiling async decode. When the background thread has finished
/// decoding the AnimatedSprite, swap it onto the solar_ceiling object and clear
/// the pending handle from state.
fn tick_solar_pending(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    // Clone the Arc handle without holding the state lock during try_lock.
    let pending_arc = st.lock().unwrap().solar_anim_pending.clone();
    if let Some(arc) = pending_arc {
        if let Ok(mut guard) = arc.try_lock() {
            if let Some(anim) = guard.take() {
                if let Some(obj) = c.get_game_object_mut("solar_ceiling") {
                    obj.size = (VW, SPACE_SOLAR_H);
                    obj.set_image(anim.get_current_image());
                    obj.set_animation(anim);
                    obj.visible = true;
                }
                let mut s = st.lock().unwrap();
                s.solar_anim_pending = None;
                s.solar_anim_loaded = true;
            }
        }
    }
}

fn tick_solar_screen_pos(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    // Distance-based reveal: keep native resolution and only slide vertically
    // from off-screen as the player nears the killline.
    let (py, kill_y) = {
        let s = st.lock().unwrap();
        (s.py, solar_kill_y(&s))
    };
    let dist_to_kill = (py - kill_y).max(0.0);
    let t = (1.0 - dist_to_kill / SPACE_SOLAR_REVEAL_DIST).clamp(0.0, 1.0);
    let scale = SPACE_SOLAR_FAR_SCALE + (1.0 - SPACE_SOLAR_FAR_SCALE) * t;
    let w = VW * scale;
    let h = SPACE_SOLAR_H * scale;
    let bottom_y = SPACE_SOLAR_FAR_BOTTOM_OFFSET * (1.0 - t) + SPACE_SOLAR_NEAR_BOTTOM_Y * t;
    let screen_x = -(w - VW) * 0.5;
    let screen_y = bottom_y - h;
    if let Some(obj) = c.get_game_object_mut("solar_ceiling") {
        obj.size = (w, h);
        obj.position = (screen_x, screen_y);
    }
}

pub(super) fn tick_space_camera_pub(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    tick_space_camera(c, st);
}

fn tick_space_camera(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let s = st.lock().unwrap();
    let py = s.py;
    let space_cam_y = s.space_cam_y;
    drop(s);

    // Visible height at current zoom
    let zoom = c.camera().map(|cam| cam.zoom).unwrap_or(1.0).max(0.01);
    let visible_h = VH / zoom;

    // Target camera Y: center player in view, offset up by lead amount
    let target_cam_y = py - visible_h * 0.5 - SPACE_CAM_Y_LEAD;

    // Manual lerp (not clamped to 0 like the engine's lerp_toward)
    let mut new_cam_y = space_cam_y + (target_cam_y - space_cam_y) * SPACE_CAM_LERP_IN;
    // Clamp so the bottom of the viewport never dips into the normal zone
    // (y > 0): bottom = cam_y + visible_h, so cam_y must stay <= -visible_h.
    new_cam_y = new_cam_y.min(-visible_h);

    st.lock().unwrap().space_cam_y = new_cam_y;

    if let Some(cam) = c.camera_mut() {
        cam.position.1 = new_cam_y;
    }
}

// ── Oxygen ────────────────────────────────────────────────────────────────────

fn tick_space_oxygen(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (oxygen, needs_return) = {
        let mut s = st.lock().unwrap();
        // Don't drain oxygen during entry/exit stasis.
        if s.space_stasis_active {
            return;
        }
        if s.space_oxygen > 0 {
            // "Controlled breathing" scales the drain below 1.0 (slower).
            s.oxygen_drain_accum += s.oxygen_drain_scale;
            let drain = s.oxygen_drain_accum.floor() as u32;
            if drain > 0 {
                s.oxygen_drain_accum -= drain as f32;
                s.space_oxygen = s.space_oxygen.saturating_sub(drain);
            }
            (s.space_oxygen, false)
        } else {
            // Oxygen empty: tick the grace/return delay
            let needs = if s.space_return_delay == 0 {
                true
            } else {
                s.space_return_delay -= 1;
                false
            };
            (0, needs)
        }
    };

    // Update HUD bar every 6 ticks (10 times/sec) to reduce redraws
    let q_oxy = (oxygen as f32 / SPACE_OXYGEN_TICKS as f32 * 1000.0) as u32;
    let last_q = st.lock().unwrap().hud_last_oxygen;
    if q_oxy != last_q {
        st.lock().unwrap().hud_last_oxygen = q_oxy;
        let fill = oxygen as f32 / SPACE_OXYGEN_TICKS as f32;
        crate::hud_pictures::OxygenGauge::show(c, Some(fill));

        // Low oxygen flash warning
        if oxygen == 0 {
            if let Some(cam) = c.camera_mut() {
                cam.flash_with(Color(200, 40, 40, 80), 0.4, FlashMode::Pulse, FlashEase::Sharp, 0.7, 0.0);
            }
        }
    }

    if needs_return {
        // Oxygen-out PENALTY: lose the coins collected in this space visit and
        // take a heart. Coins are only kept on a voluntary bottom-border exit.
        let over = {
            let mut s = st.lock().unwrap();
            let lost = s.space_coins_collected;
            s.coin_count = s.coin_count.saturating_sub(lost);
            s.space_coins_collected = 0;
            drop(s);
            super::hearts::lose_heart(c, st)
        };
        if over {
            // Out of hearts: oxygen death.
            let mut s = st.lock().unwrap();
            s.space_extract = false;
            s.space_oxygen = 0;
            drop(s);
            c.set_var("died_to_oxygen", true);
            return;
        }
        let mut s = st.lock().unwrap();
        s.space_extract = true;
        s.space_oxygen = 0;
        drop(s);
        if let Some(cam) = c.camera_mut() {
            cam.flash_with(Color(200, 40, 40, 80), 0.4, FlashMode::Pulse, FlashEase::Sharp, 0.7, 0.0);
        }
        return;
    }
}

// ── Welcome text ──────────────────────────────────────────────────────────────

fn tick_space_welcome_text(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let ticks = {
        let mut s = st.lock().unwrap();
        if s.space_welcome_ticks > 0 {
            s.space_welcome_ticks -= 1;
        }
        s.space_welcome_ticks
    };

    if ticks == 0 { sv(c, "space_welcome_text", false); }
}

// ── Planet orbit capture (space mode) ───────────────────────────────────────
/// Orbit capture around space planets: staying on a held orbit, and taking one up near a surface.
struct OrbitCapture {
    centre: (f32, f32),
    surface_r: f32,
}

impl OrbitCapture {
    /// Holds or takes up a planet orbit in space; a hook grab or stasis lets go of it.
    fn tick(canvas: &Canvas, st: &Arc<Mutex<State>>) {
        // Read in place under the lock (canvas reads never take it): a copy of the planet id list
        // each tick in space was an allocation per id per tick.
        let mut guard = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = &mut *guard;
        if !state.in_space_mode || state.space_stasis_active || state.hooked {
            state.space_orbit_locked_planet.clear();
            state.space_orbit_speed = 0.0;
            return;
        }
        if !state.space_orbit_locked_planet.is_empty() {
            if Self::hold_locked_orbit(canvas, state) {
                return;
            }
            // Locked planet went away; clear lock and allow reacquire.
            state.space_orbit_locked_planet.clear();
            state.space_orbit_speed = 0.0;
        }
        Self::acquire(canvas, state);
    }

    /// The planet's centre and surface radius, if it is on screen.
    fn of(canvas: &Canvas, id: &str) -> Option<Self> {
        let planet = canvas.get_game_object(id).filter(|planet| planet.visible)?;
        let surface_r = planet.planet_radius.unwrap_or(planet.size.0 * 0.5);
        Some(Self { centre: (planet.position.0 + surface_r, planet.position.1 + surface_r), surface_r })
    }

    /// Keeps the player on the locked planet's orbit for a smooth perfect ring; false when that
    /// planet is gone.
    fn hold_locked_orbit(canvas: &Canvas, state: &mut State) -> bool {
        let Some(orbit) = Self::of(canvas, &state.space_orbit_locked_planet) else { return false };
        let (cx, cy) = orbit.centre;
        let (dx, dy) = (state.px - cx, state.py - cy);
        let dist = (dx * dx + dy * dy).sqrt().max(1.0);
        let (nx, ny) = (dx / dist, dy / dist);
        let tangential_v = if state.space_orbit_speed.abs() >= SPACE_PLANET_ORBIT_MIN_TANGENTIAL {
            state.space_orbit_speed
        } else {
            let cross = dx * state.vy - dy * state.vx;
            let sign = if cross.abs() > 0.001 { cross.signum() } else { 1.0 };
            SPACE_PLANET_ORBIT_MIN_TANGENTIAL * sign
        };
        orbit.place(state, (nx, ny), tangential_v);
        true
    }

    /// Takes up the orbit of the nearest planet whose capture ring the player is inside.
    fn acquire(canvas: &Canvas, state: &mut State) {
        let (px, py, vx, vy) = (state.px, state.py, state.vx, state.vy);
        let mut best: Option<(usize, f32, Self)> = None;
        for (index, id) in state.space_planet_live.iter().enumerate() {
            let Some(orbit) = Self::of(canvas, id) else { continue };
            let (dx, dy) = (px - orbit.centre.0, py - orbit.centre.1);
            let dist = (dx * dx + dy * dy).sqrt();
            let capture_r = orbit.surface_r + PLAYER_R + SPACE_PLANET_ORBIT_CAPTURE_PAD;
            if dist > capture_r || best.as_ref().is_some_and(|(_, best_dist, _)| dist >= *best_dist) {
                continue;
            }
            best = Some((index, dist, orbit));
        }
        let Some((index, dist, orbit)) = best else { return };
        let (cx, cy) = orbit.centre;
        let safe_dist = dist.max(1.0);
        let (nx, ny) = ((px - cx) / safe_dist, (py - cy) / safe_dist);
        let mut tangential_v = vx * -ny + vy * nx;
        if tangential_v.abs() < SPACE_PLANET_ORBIT_MIN_TANGENTIAL {
            let cross = (px - cx) * vy - (py - cy) * vx;
            let sign = if cross.abs() > 0.001 {
                cross.signum()
            } else if tangential_v >= 0.0 {
                1.0
            } else {
                -1.0
            };
            tangential_v = SPACE_PLANET_ORBIT_MIN_TANGENTIAL * sign;
        }
        orbit.place(state, (nx, ny), tangential_v);
        state.space_orbit_locked_planet.clone_from(&state.space_planet_live[index]);
    }

    /// Puts the player on the orbit ring along `normal`, moving along it at `tangential_v`.
    fn place(&self, state: &mut State, normal: (f32, f32), tangential_v: f32) {
        let tangential_v = tangential_v.clamp(-SPACE_PLANET_ORBIT_MAX_TANGENTIAL, SPACE_PLANET_ORBIT_MAX_TANGENTIAL);
        let orbit_r = self.surface_r + PLAYER_R + SPACE_PLANET_ORBIT_ALT_PAD;
        let (nx, ny) = normal;
        state.px = self.centre.0 + nx * orbit_r;
        state.py = self.centre.1 + ny * orbit_r;
        state.vx = -ny * tangential_v;
        state.vy = nx * tangential_v;
        state.space_orbit_speed = tangential_v;
    }
}

// ── Planet pulse ──────────────────────────────────────────────────────────────

/// The slow breathing of every planet's glow in space.
struct PlanetPulse;

impl PlanetPulse {
    /// Pulses every planet's glow and turns the black holes.
    fn tick(canvas: &mut Canvas, st: &Arc<Mutex<State>>, frame: u32) {
        // Read in place under the lock (the canvas calls below never take it).
        let state = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let glow = Self::glow_at(frame);
        for (id, _gravity_r, _strength) in &state.space_planet_data {
            if let Some(planet) = canvas.get_game_object_mut(id) {
                Self::apply(planet, &glow);
            }
        }
        // Black holes: subtle swirl, a visual-only spin.
        for (id, _gravity_r, _strength) in &state.space_blackhole_data {
            if let Some(hole) = canvas.get_game_object_mut(id) {
                hole.rotation = (hole.rotation + 0.12).rem_euclid(360.0);
            }
        }
    }

    fn glow_at(frame: u32) -> GlowConfig {
        let t = frame as f32 * 0.018;
        let pulse = 0.82 + 0.18 * ((t.sin() + 1.0) * 0.5);
        let (pr, pg, pb) = C_SPACE_PLANET[0];
        GlowConfig { color: Color(pr, pg, pb, (55.0 * pulse) as u8), width: 18.0 * pulse }
    }

    /// Sets `glow` unless the planet already shows one that draws the same: setting a glow
    /// rebuilds the object's highlight, and most ticks of the pulse change nothing drawn.
    fn apply(planet: &mut GameObject, glow: &GlowConfig) {
        let shown = planet.highlight.as_ref().and_then(|effect| effect.glow.as_ref());
        let is_same = shown.is_some_and(|shown| {
            shown.color == glow.color && Self::halo_texels(planet, shown.width) == Self::halo_texels(planet, glow.width)
        });
        if !is_same {
            planet.set_glow(glow.clone());
        }
    }

    /// How many texels of the planet's picture a glow of `width` pads it by, as the engine sizes
    /// a pixel-outline halo (`outline_glow::pad_texels`, clamped to 2..=48): the halo is drawn
    /// from this and the colour alone. The picture is `images::planet_img`'s, `ceil(diameter)`
    /// texels across.
    fn halo_texels(planet: &GameObject, width: f32) -> u32 {
        let diameter = planet.size.0;
        let per_unit = diameter.ceil().max(2.0) / diameter.max(f32::EPSILON);
        ((width * per_unit).ceil() as u32).clamp(2, 48)
    }
}

// ── Space object spawning ─────────────────────────────────────────────────────

fn tick_space_spawning(c: &mut Canvas, st: &Arc<Mutex<State>>, _frame: u32) {
    spawn_space_hooks(c, st);
    spawn_space_planets(c, st);
    spawn_space_coins(c, st);
    spawn_space_sun_bonus_clusters(c, st);
    spawn_space_red_coins(c, st);
    spawn_space_blackholes(c, st);
    spawn_space_asteroids(c, st);
}

fn spawn_space_coin_pick(c: &mut Canvas, st: &Arc<Mutex<State>>, x: f32, y: f32, high_chance: f32) {
    let (id, radius) = {
        let mut s = st.lock().unwrap();
        let roll = lcg(&mut s.seed);
        let blue_chance = (SPACE_CATCOIN_BLUE_CHANCE + high_chance * 0.20).clamp(0.0, 0.65);
        let red_chance = (SPACE_CATCOIN_RED_CHANCE + high_chance * 0.24).clamp(0.0, 0.35);
        let rare_roll = roll;
        let kind = if rare_roll < red_chance {
            SPACE_COIN_KIND_CAT_RED
        } else if rare_roll < red_chance + blue_chance {
            SPACE_COIN_KIND_CAT_BLUE
        } else {
            SPACE_COIN_KIND_CAT
        };

        match kind {
            SPACE_COIN_KIND_CAT => {
                if let Some(id) = s.space_coin_free.pop() {
                    s.space_coin_live.push(id.clone());
                    if s.space_coin_rightmost < x {
                        s.space_coin_rightmost = x;
                    }
                    (id, SPACE_COIN_R)
                } else if let Some(id) = s.space_blue_coin_free.pop() {
                    s.space_blue_coin_live.push(id.clone());
                    (id, SPACE_RED_COIN_R)
                } else if let Some(id) = s.space_red_coin_free.pop() {
                    s.space_red_coin_live.push(id.clone());
                    (id, SPACE_RED_COIN_R)
                } else {
                    return;
                }
            }
            SPACE_COIN_KIND_CAT_BLUE => {
                if let Some(id) = s.space_blue_coin_free.pop() {
                    s.space_blue_coin_live.push(id.clone());
                    (id, SPACE_RED_COIN_R)
                } else if let Some(id) = s.space_coin_free.pop() {
                    s.space_coin_live.push(id.clone());
                    if s.space_coin_rightmost < x {
                        s.space_coin_rightmost = x;
                    }
                    (id, SPACE_COIN_R)
                } else if let Some(id) = s.space_red_coin_free.pop() {
                    s.space_red_coin_live.push(id.clone());
                    (id, SPACE_RED_COIN_R)
                } else {
                    return;
                }
            }
            _ => {
                if let Some(id) = s.space_red_coin_free.pop() {
                    s.space_red_coin_live.push(id.clone());
                    (id, SPACE_RED_COIN_R)
                } else if let Some(id) = s.space_blue_coin_free.pop() {
                    s.space_blue_coin_live.push(id.clone());
                    (id, SPACE_RED_COIN_R)
                } else if let Some(id) = s.space_coin_free.pop() {
                    s.space_coin_live.push(id.clone());
                    if s.space_coin_rightmost < x {
                        s.space_coin_rightmost = x;
                    }
                    (id, SPACE_COIN_R)
                } else {
                    return;
                }
            }
        }
    };

    if let Some(obj) = c.get_game_object_mut(&id) {
        obj.position = (x - radius, y - radius);
        obj.size = (radius * 2.0, radius * 2.0);
        obj.visible = true;
        reset_coin_anim_frame(obj, 0);
    }
}

fn spawn_space_sun_bonus_clusters(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (spawn_cluster, hook_ids, px, seed_snapshot, count) = {
        let mut s = st.lock().unwrap();
        if lcg(&mut s.seed) > SPACE_SUN_BONUS_CLUSTER_CHANCE {
            return;
        }
        let count = SPACE_SUN_BONUS_CLUSTER_COINS_MIN
            + ((lcg(&mut s.seed) * (SPACE_SUN_BONUS_CLUSTER_COINS_MAX - SPACE_SUN_BONUS_CLUSTER_COINS_MIN + 1) as f32) as usize)
                .min(SPACE_SUN_BONUS_CLUSTER_COINS_MAX - SPACE_SUN_BONUS_CLUSTER_COINS_MIN);
        let hook_ids = s.space_hook_live.clone();
        (true, hook_ids, s.px, s.seed, count)
    };

    if !spawn_cluster {
        return;
    }

    let y_min = SPACE_HOOK_SUN_SAFETY_BAND_MIN.max(SPACE_HOOK_SUN_ZONE_Y_MIN);
    let y_max = SPACE_HOOK_SUN_SAFETY_BAND_MAX.min(SPACE_HOOK_SUN_ZONE_Y_MAX);
    let mut candidates: Vec<(f32, f32)> = Vec::new();
    for id in &hook_ids {
        let Some(obj) = c.get_game_object(id) else { continue; };
        if !obj.visible {
            continue;
        }
        let hx = obj.position.0 + obj.size.0 * 0.5;
        let hy = obj.position.1 + obj.size.1 * 0.5;
        if hx < px + VW * 0.2 || hx > px + GEN_AHEAD {
            continue;
        }
        if hy < y_min || hy > y_max {
            continue;
        }
        candidates.push((hx, hy));
    }
    if candidates.is_empty() {
        return;
    }

    let mut local_seed = seed_snapshot ^ 0x9E37_79B9_7F4A_7C15;
    let pick = (lcg(&mut local_seed) * candidates.len() as f32) as usize;
    let (center_x, center_y) = candidates[pick.min(candidates.len() - 1)];
    let ring_r = SPACE_SUN_BONUS_CLUSTER_RING_R;
    let phase = lcg(&mut local_seed) * std::f32::consts::TAU;
    for i in 0..count {
        let t = i as f32 / count as f32;
        let theta = phase + t * std::f32::consts::TAU;
        let x = center_x + ring_r * theta.cos();
        let y = center_y + ring_r * theta.sin();
        spawn_space_coin_pick(c, st, x, y, SPACE_SUN_BONUS_RED_CHANCE);
    }
}

fn spawn_space_hooks(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < SPACE_HOOK_SPAWN_BUDGET
        && !s.space_hook_free.is_empty()
        && s.space_hook_rightmost < s.px + GEN_AHEAD
    {
        // 4 vertical bands, biased toward the solar safety zone for late recoveries.
        let roll = lcg(&mut s.seed);
        let band = if roll < 0.22 {
            0
        } else if roll < 0.46 {
            1
        } else if roll < 0.66 {
            2
        } else {
            3
        };
        let gap = match band {
            3 => lcg_range(&mut s.seed, SPACE_HOOK_SUN_GAP_MIN, SPACE_HOOK_SUN_GAP_MAX),
            _ => lcg_range(&mut s.seed, SPACE_HOOK_GAP_MIN, SPACE_HOOK_GAP_MAX),
        };
        let x   = s.space_hook_rightmost + gap;
        // Distribute across 4 vertical bands so hooks exist everywhere, with
        // extra density near the solar ceiling where the player needs them most.
        let y = match band {
            0 => lcg_range(&mut s.seed, SPACE_HOOK_Y_SHALLOW_MIN, SPACE_HOOK_Y_SHALLOW_MAX),
            1 => lcg_range(&mut s.seed, SPACE_HOOK_Y_MID_MIN,     SPACE_HOOK_Y_MID_MAX),
            2 => lcg_range(&mut s.seed, SPACE_HOOK_Y_DEEP_MIN,    SPACE_HOOK_Y_DEEP_MAX),
            _ => lcg_range(&mut s.seed, SPACE_HOOK_SUN_SAFETY_BAND_MIN, SPACE_HOOK_SUN_SAFETY_BAND_MAX),
        };
        let Some(id) = s.space_hook_free.pop() else { break; };
        s.space_hook_live.push(id.clone());
        s.space_hook_rightmost = x;
        spawned += 1;
        let size     = lcg_range(&mut s.seed, SPACE_ASTEROID_SIZE_MIN, SPACE_ASTEROID_SIZE_MAX);
        let drift_vx = lcg_range(&mut s.seed, SPACE_ASTEROID_VX_MIN, SPACE_ASTEROID_VX_MAX);
        let drift_vy = lcg_range(&mut s.seed, SPACE_ASTEROID_VY_MIN, SPACE_ASTEROID_VY_MAX);
        let rot_mom  = (lcg(&mut s.seed) - 0.5) * 0.016;
        drop(s);

        if let Some(obj) = c.get_game_object_mut(&id) {
            obj.position          = (x - size * 0.5, y - size * 0.5);
            obj.size              = (size, size);
            obj.momentum          = (drift_vx, drift_vy);
            obj.rotation_momentum = rot_mom;
            obj.visible           = true;
            // Set GIF animation lazily at spawn time (not at boot) to avoid
            // ticking 160 invisible sprites every frame.
            if obj.animated_sprite.is_none() {
                if let Some(anim) = super::bootstrap::hook_asteroid_anim_for_spawn() {
                    obj.set_animation(anim);
                }
            }
        }

        s = st.lock().unwrap();
    }
}

fn spawn_space_planets(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < SPACE_PLANET_SPAWN_BUDGET
        && !s.space_planet_free.is_empty()
        && s.space_planet_rightmost < s.px + GEN_AHEAD
    {
        let gap  = lcg_range(&mut s.seed, SPACE_PLANET_GAP_MIN, SPACE_PLANET_GAP_MAX);
        let x    = s.space_planet_rightmost + gap;
        let y    = lcg_range(&mut s.seed, SPACE_PLANET_Y_MIN, SPACE_PLANET_Y_MAX);
        let large = lcg(&mut s.seed) < 0.35;
        let visual_r = if large {
            lcg_range(&mut s.seed, SPACE_PLANET_RADIUS_LG_MIN, SPACE_PLANET_RADIUS_LG_MAX)
        } else {
            lcg_range(&mut s.seed, SPACE_PLANET_RADIUS_SM_MIN, SPACE_PLANET_RADIUS_SM_MAX)
        };
        let gravity_r = visual_r * SPACE_PLANET_GRAV_R_MULT;
        let color_idx = (lcg(&mut s.seed) * C_SPACE_PLANET.len() as f32) as usize;
        let Some(id) = s.space_planet_free.pop() else { break; };
        s.space_planet_live.push(id.clone());
        s.space_planet_data.push((id.clone(), gravity_r, SPACE_PLANET_GRAV_STRENGTH));
        let prev_planet_id = if s.space_planet_live.len() >= 2 {
            Some(s.space_planet_live[s.space_planet_live.len() - 2].clone())
        } else {
            None
        };
        s.space_planet_rightmost = x;
        spawned += 1;

        // Collect coin arc IDs (fixed variant per dedicated pool) and nearby hook IDs
        let arc_count = SPACE_COIN_ARC_COUNT;
        let red_count = (arc_count as f32 * SPACE_COIN_ARC_RED_FRAC).floor() as usize;
        let normal_count = arc_count - red_count;
        let arc_coin_ids: Vec<(String, u8)> = {
            let mut ids: Vec<(String, u8)> = Vec::new();
            for _ in 0..normal_count {
                if let Some(cid) = s.space_coin_free.pop() {
                    ids.push((cid, SPACE_COIN_KIND_CAT));
                }
            }
            for _ in 0..red_count {
                let kind = if lcg(&mut s.seed) < 0.30 {
                    SPACE_COIN_KIND_CAT_RED
                } else {
                    SPACE_COIN_KIND_CAT_BLUE
                };
                let picked = if kind == SPACE_COIN_KIND_CAT_RED {
                    s.space_red_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT_RED))
                } else {
                    s.space_blue_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT_BLUE))
                }
                .or_else(|| s.space_blue_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT_BLUE)))
                .or_else(|| s.space_red_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT_RED)))
                .or_else(|| s.space_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT)));
                if let Some(entry) = picked {
                    ids.push(entry);
                }
            }
            ids
        };
        let hook_ids: Vec<String> = (0..SPACE_PLANET_NEARBY_HOOKS)
            .filter_map(|_| s.space_hook_free.pop())
            .collect();
        drop(s);

        // Rebuild planet
        let (pr, pg, pb) = C_SPACE_PLANET[color_idx % C_SPACE_PLANET.len()];
        // Body-only image: visual_r for both params, no ring padding
        let img = planet_img_cached(visual_r, visual_r, pr, pg, pb);
        let d   = visual_r * 2.0;
        if let Some(obj) = c.get_game_object_mut(&id) {
            obj.position      = (x - visual_r, y - visual_r);
            obj.size          = (d, d);
            obj.planet_radius  = Some(visual_r);
            obj.collision_mode = CollisionMode::Solid(CollisionShape::Circle { radius: visual_r }); // match current visual size
            obj.visible        = true;
            obj.set_image(Image { recolor: None, shape: ShapeType::Ellipse(0.0, (d, d), 0.0), image: img, color: None });
            obj.set_glow(GlowConfig { color: Color(pr, pg, pb, 55), width: 18.0 });
        }

        // Place coin arc around planet. Clamp to at least planet surface + coin radius
        // so no orbit coin can land inside the planet body.
        let arc_r = (visual_r * SPACE_COIN_ARC_RADIUS_MULT).max(visual_r + SPACE_COIN_R + 24.0);
        let n_arc = arc_coin_ids.len();
        let step = if n_arc > 0 { std::f32::consts::TAU / n_arc as f32 } else { 0.0 };
        let phase_offset: f32 = std::f32::consts::FRAC_PI_2; // start at top
        for (i, (cid, kind)) in arc_coin_ids.iter().enumerate() {
            let theta = phase_offset + step * i as f32;
            let cx = x + arc_r * theta.cos();
            let cy = y + arc_r * theta.sin();
            if *kind == SPACE_COIN_KIND_CAT {
                if let Some(obj) = c.get_game_object_mut(cid) {
                    obj.position = (cx - SPACE_COIN_R, cy - SPACE_COIN_R);
                    obj.size     = (SPACE_COIN_R * 2.0, SPACE_COIN_R * 2.0);
                    obj.visible  = true;
                    reset_coin_anim_frame(obj, 0);
                }
            } else {
                if let Some(obj) = c.get_game_object_mut(cid) {
                    obj.position = (cx - SPACE_RED_COIN_R, cy - SPACE_RED_COIN_R);
                    obj.size     = (SPACE_RED_COIN_R * 2.0, SPACE_RED_COIN_R * 2.0);
                    obj.visible  = true;
                    reset_coin_anim_frame(obj, 0);
                }
            }
        }
        // Register arc coins
        {
            let mut s = st.lock().unwrap();
            for (cid, kind) in arc_coin_ids {
                if kind == SPACE_COIN_KIND_CAT_RED {
                    s.space_red_coin_live.push(cid);
                } else if kind == SPACE_COIN_KIND_CAT_BLUE {
                    s.space_blue_coin_live.push(cid);
                } else {
                    s.space_coin_live.push(cid);
                    if s.space_coin_rightmost < x { s.space_coin_rightmost = x; }
                }
            }
        }

        // Place hooks at cardinal offsets from planet
        let offsets: &[(f32, f32)] = &[
            (-(visual_r + SPACE_PLANET_HOOK_OFFSET), 0.0),
            ( visual_r + SPACE_PLANET_HOOK_OFFSET,  0.0),
            (0.0, -(visual_r + SPACE_PLANET_HOOK_OFFSET)),
        ];
        let mut hook_points: Vec<(f32, f32)> = Vec::new();
        {
            let mut s = st.lock().unwrap();
            for (hook_id, &(ox, oy)) in hook_ids.iter().zip(offsets.iter()) {
                let hx = x + ox;
                let hy = y + oy;
            hook_points.push((hx, hy));
                s.space_hook_live.push(hook_id.clone());
                if s.space_hook_rightmost < hx { s.space_hook_rightmost = hx; }
                drop(s);
                if let Some(obj) = c.get_game_object_mut(hook_id) {
                    obj.position = (hx - HOOK_ARTIFACT_R, hy - HOOK_ARTIFACT_R);
                    obj.size     = (HOOK_ARTIFACT_R * 2.0, HOOK_ARTIFACT_R * 2.0);
                    obj.visible  = true;
                    ensure_hook_anim(obj);
                    if let Some(sprite) = &mut obj.animated_sprite { sprite.reset(); sprite.set_fps(0.001); }
                }
                s = st.lock().unwrap();
            }
        }

        // Intra-planet hook-to-hook guide lines are intentionally omitted; the
        // straight segments visually cut through planet centers.

        if let Some(prev_id) = &prev_planet_id {
            if let Some(prev) = c.get_game_object(prev_id) {
                let pa = (prev.position.0 + prev.size.0 * 0.5, prev.position.1 + prev.size.1 * 0.5);
                let pb = (x, y);
                for i in 0..SPACE_PLANET_LINK_COINS {
                    let denom = (SPACE_PLANET_LINK_COINS - 1).max(1) as f32;
                    let t01 = i as f32 / denom;
                    let t = SPACE_PLANET_LINK_T_MIN
                        + (SPACE_PLANET_LINK_T_MAX - SPACE_PLANET_LINK_T_MIN) * t01;
                    let cx = pa.0 + (pb.0 - pa.0) * t;
                    let cy_mid = pa.1 + (pb.1 - pa.1) * t;
                    let wave = ((t01 * std::f32::consts::PI).sin() - 0.5) * 46.0;
                    spawn_space_coin_pick(c, st, cx, cy_mid + wave, SPACE_PLANET_LINK_RED_CHANCE);
                }
            }
        }

        s = st.lock().unwrap();
    }
}

fn spawn_space_coins(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < SPACE_COIN_SPAWN_BUDGET
        && !s.space_coin_free.is_empty()
        && s.space_coin_rightmost < s.px + GEN_AHEAD
    {
        let gap = lcg_range(&mut s.seed, SPACE_COIN_GAP_MIN, SPACE_COIN_GAP_MAX);
        let x_start = s.space_coin_rightmost + gap;
        let y_base = lcg_range(&mut s.seed, SPACE_COIN_FORMATION_Y_MIN, SPACE_COIN_FORMATION_Y_MAX);
        let mut ids: Vec<String> = Vec::new();
        for _ in 0..SPACE_COIN_FORMATION_COUNT {
            let Some(id) = s.space_coin_free.pop() else { break; };
            ids.push(id);
        }
        if ids.is_empty() {
            break;
        }
        let x_end = x_start + SPACE_COIN_FORMATION_SPACING * (ids.len().saturating_sub(1) as f32);
        s.space_coin_rightmost = x_end;
        spawned += 1;
        drop(s);

        for (i, id) in ids.iter().enumerate() {
            let x = x_start + i as f32 * SPACE_COIN_FORMATION_SPACING;
            let wave = (i as f32 / (SPACE_COIN_FORMATION_COUNT.max(2) - 1) as f32) * std::f32::consts::PI;
            let y = y_base + wave.sin() * SPACE_COIN_FORMATION_ARC_RISE;
            if let Some(obj) = c.get_game_object_mut(id) {
                obj.position = (x - SPACE_COIN_R, y - SPACE_COIN_R);
                obj.size     = (SPACE_COIN_R * 2.0, SPACE_COIN_R * 2.0);
                obj.visible  = true;
                reset_coin_anim_frame(obj, 0);
            }
        }

        s = st.lock().unwrap();
        s.space_coin_live.extend(ids.into_iter());
    }
}

// ── Space oxygen pickups (extend the oxygen meter) ────────────────────────────

fn spawn_space_oxygen_pickups(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < SPACE_OXYGEN_PICKUP_SPAWN_BUDGET
        && !s.space_oxygen_pickup_free.is_empty()
        && s.space_oxygen_pickup_rightmost < s.px + GEN_AHEAD
    {
        let gap = lcg_range(&mut s.seed, SPACE_OXYGEN_PICKUP_GAP_MIN, SPACE_OXYGEN_PICKUP_GAP_MAX);
        let x = s.space_oxygen_pickup_rightmost + gap;
        let y = lcg_range(&mut s.seed, SPACE_OXYGEN_PICKUP_Y_MIN, SPACE_OXYGEN_PICKUP_Y_MAX);
        let Some(id) = s.space_oxygen_pickup_free.pop() else { break; };
        s.space_oxygen_pickup_live.push(id.clone());
        if x > s.space_oxygen_pickup_rightmost {
            s.space_oxygen_pickup_rightmost = x;
        }
        spawned += 1;
        drop(s);
        if let Some(obj) = c.get_game_object_mut(&id) {
            let r = SPACE_OXYGEN_PICKUP_R;
            obj.position = (x - r, y - r);
            obj.size = (r * 2.0, r * 2.0);
            obj.rotation = 90.0; // canister drawn upright; rotate 90° CW so it reads as a canister
            obj.visible = true;
            obj.gravity = 0.0;
            obj.momentum = (0.0, 0.0);
        }
        s = st.lock().unwrap();
    }
}

fn tick_space_oxygen_pickups(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (px, py) = {
        let s = st.lock().unwrap();
        (s.px, s.py)
    };
    let live: Vec<String> = {
        let state = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.space_oxygen_pickup_live.is_empty() { return; }
        state.space_oxygen_pickup_live.clone()
    };
    let mut collect: Vec<String> = Vec::new();
    let mut cull: Vec<String> = Vec::new();
    let cutoff = px - VW * 3.0;
    for id in &live {
        let Some(obj) = c.get_game_object(id) else { continue; };
        if !obj.visible {
            cull.push(id.clone());
            continue;
        }
        let cx = obj.position.0 + obj.size.0 * 0.5;
        let cy = obj.position.1 + obj.size.1 * 0.5;
        let rr = PLAYER_R + SPACE_OXYGEN_PICKUP_R;
        if (cx - px) * (cx - px) + (cy - py) * (cy - py) < rr * rr {
            collect.push(id.clone());
        } else if obj.position.0 + obj.size.0 < cutoff {
            cull.push(id.clone());
        }
    }
    if collect.is_empty() && cull.is_empty() {
        return;
    }

    let mut s = st.lock().unwrap();
    for id in &collect {
        s.space_oxygen = (s.space_oxygen + SPACE_OXYGEN_PICKUP_AMOUNT).min(SPACE_OXYGEN_TICKS);
        s.space_oxygen_pickup_live.retain(|n| n != id);
        s.space_oxygen_pickup_free.push(id.clone());
    }
    for id in &cull {
        s.space_oxygen_pickup_live.retain(|n| n != id);
        s.space_oxygen_pickup_free.push(id.clone());
    }
    drop(s);

    for id in collect.iter().chain(cull.iter()) {
        if let Some(obj) = c.get_game_object_mut(id) {
            obj.visible = false;
        }
    }
    if !collect.is_empty() {
        c.play_sound_bytes_with(ASSET_COIN_SFX_1, SoundOptions::new().volume(sfx_vol(c, 0.4)));
    }
}

fn spawn_space_blackholes(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < SPACE_BLACKHOLE_SPAWN_BUDGET
        && !s.space_blackhole_free.is_empty()
        && s.space_blackhole_rightmost < s.px + GEN_AHEAD
    {
        let gap    = lcg_range(&mut s.seed, SPACE_BLACKHOLE_GAP_MIN, SPACE_BLACKHOLE_GAP_MAX);
        let x      = s.space_blackhole_rightmost + gap;
        let y      = lcg_range(&mut s.seed, SPACE_BLACKHOLE_Y_MIN, SPACE_BLACKHOLE_Y_MAX);
        let radius = lcg_range(&mut s.seed, SPACE_BLACKHOLE_RADIUS_MIN, SPACE_BLACKHOLE_RADIUS_MAX);
        let Some(id) = s.space_blackhole_free.pop() else { break; };
        s.space_blackhole_live.push(id.clone());
        s.space_blackhole_data.push((id.clone(), radius, SPACE_BLACKHOLE_GRAV_STRENGTH));
        s.space_blackhole_rightmost = x;
        // Start gwell active with a random remaining time so they don't all sync
        let initial_ticks = (lcg(&mut s.seed) * GWELL_ON_TICKS as f32) as u32 + 1;
        s.space_gwell_timers.push((id.clone(), initial_ticks, true));
        spawned += 1;

        let hook_ids: Vec<String> = (0..SPACE_GWELL_NEARBY_HOOKS)
            .filter_map(|_| s.space_hook_free.pop())
            .collect();
        drop(s);

        // Use gravity well ring visual (semi-transparent, visible but subtle)
        let visual_r = blackhole_visual_r(radius);
        let d = visual_r * 2.0;
        if let Some(obj) = c.get_game_object_mut(&id) {
            obj.position      = (x - visual_r, y - visual_r);
            obj.size          = (d, d);
            // Include black holes in the player's gravity_target="space_planet"
            // filter; radius is the gravity-core radius (visual ring is 3x radius).
            obj.planet_radius = Some(blackhole_influence_r(radius));
            if !obj.tags.iter().any(|t| t == "space_planet") {
                obj.tags.push("space_planet".to_string());
            }
            obj.visible       = true;
            obj.set_animation(vortex_template());
        }

        // Place nearby hooks so the player can escape the gravity pull
        let hook_offsets: &[(f32, f32)] = &[
            (-(visual_r + SPACE_GWELL_HOOK_OFFSET), 0.0),
            ( visual_r + SPACE_GWELL_HOOK_OFFSET,   0.0),
        ];
        {
            let mut s = st.lock().unwrap();
            for (hook_id, &(ox, oy)) in hook_ids.iter().zip(hook_offsets.iter()) {
                let hx = x + ox;
                let hy = y + oy;
                s.space_hook_live.push(hook_id.clone());
                if s.space_hook_rightmost < hx { s.space_hook_rightmost = hx; }
                drop(s);
                if let Some(obj) = c.get_game_object_mut(hook_id) {
                    obj.position = (hx - HOOK_ARTIFACT_R, hy - HOOK_ARTIFACT_R);
                    obj.size     = (HOOK_ARTIFACT_R * 2.0, HOOK_ARTIFACT_R * 2.0);
                    obj.visible  = true;
                    ensure_hook_anim(obj);
                    if let Some(sprite) = &mut obj.animated_sprite { sprite.reset(); sprite.set_fps(0.001); }
                }
                s = st.lock().unwrap();
            }
        }

        s = st.lock().unwrap();
    }
}

// ── Gravity well tick (space zone) ───────────────────────────────────────────

fn tick_space_gwells(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut guard = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Split borrows of the one state, read in place rather than cloned every tick.
    let state = &mut *guard;
    let mut toggle_ids: Vec<(String, bool)> = Vec::new();
    let marker_fx = &state.space_bh_teleport_fx;

    for (id, remaining, active) in &mut state.space_gwell_timers {
        if marker_fx.iter().any(|(mid, _, _)| mid == id) {
            continue;
        }
        if *remaining > 0 { *remaining -= 1; }
        if *remaining == 0 {
            *active = !*active;
            *remaining = if *active { GWELL_ON_TICKS } else { GWELL_OFF_TICKS };
            toggle_ids.push((id.clone(), *active));
        }
    }

    let (timers, bh_data) = (&state.space_gwell_timers, &state.space_blackhole_data);

    for (id, now_active) in &toggle_ids {
        if let Some(obj) = c.get_game_object_mut(id) {
            let gravity_r = bh_data
                .iter()
                .find(|(bid, _, _)| bid == id)
                .map(|(_, r, _)| *r)
                .unwrap_or(SPACE_BLACKHOLE_RADIUS_MIN);
            if *now_active {
                obj.planet_radius = Some(blackhole_influence_r(gravity_r));
                obj.set_animation(vortex_template());
            } else {
                obj.planet_radius = None;
                obj.set_animation(gwelloff_template());
            }
        }
    }

    // Pulse active wells
    for (id, _, active) in timers {
        if !active || marker_fx.iter().any(|(mid, _, _)| mid == id) { continue; }
        if let Some(obj) = c.get_game_object_mut(id) {
            obj.rotation = (obj.rotation + 0.08).rem_euclid(360.0);
        }
    }
}

fn tick_space_blackhole_teleport(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let guard = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (hooked, stasis, px, py) = (guard.hooked, guard.space_stasis_active, guard.px, guard.py);
    let state_now = if !hooked && !stasis { Some(guard) } else { drop(guard); None };

    // Well lists are read in place, not cloned every tick. The lock goes
    // before the teleport takes it again.
    if let Some(s) = state_now {
        let mut trigger_id: Option<String> = None;
        let mut trigger_core_r = SPACE_BLACKHOLE_RADIUS_MIN;
        let (bh_data, timers, marker_fx) = (&s.space_blackhole_data, &s.space_gwell_timers, &s.space_bh_teleport_fx);
        for (id, core_r, _strength) in bh_data {
            if marker_fx.iter().any(|(mid, _, _)| mid == id) {
                continue;
            }
            let is_active = timers
                .iter()
                .find(|(tid, _, _)| tid == id)
                .map(|(_, _, active)| *active)
                .unwrap_or(false);
            if !is_active {
                continue;
            }
            let Some(obj) = c.get_game_object(id) else { continue; };
            if !obj.visible {
                continue;
            }
            let cx = obj.position.0 + obj.size.0 * 0.5;
            let cy = obj.position.1 + obj.size.1 * 0.5;
            let dx = px - cx;
            let dy = py - cy;
            let core_hit_r = core_r * SPACE_BLACKHOLE_TELEPORT_CORE_FRAC;
            if dx * dx + dy * dy <= core_hit_r * core_hit_r {
                trigger_id = Some(id.clone());
                trigger_core_r = *core_r;
                break;
            }
        }
        drop(s);

        if let Some(hit_id) = trigger_id {
            let (tx, ty, nvx, nvy, cam_x, cam_y) = {
                let mut s = st.lock().unwrap();
                let kill_y = solar_kill_y(&s);
                let y_min = kill_y + SPACE_BLACKHOLE_TELEPORT_SAFE_FROM_SUN;
                let y_max = SPACE_RETURN_Y - SPACE_BLACKHOLE_TELEPORT_SAFE_FROM_RETURN;
                let y_dir = if lcg(&mut s.seed) < 0.5 { -1.0 } else { 1.0 };
                let y_offset = lcg_range(
                    &mut s.seed,
                    SPACE_BLACKHOLE_TELEPORT_Y_OFFSET_MIN,
                    SPACE_BLACKHOLE_TELEPORT_Y_OFFSET_MAX,
                );
                let safe_y = (s.py + y_dir * y_offset).clamp(y_min, y_max);

                let mut x_dir = if s.vx >= 0.0 { 1.0 } else { -1.0 };
                if lcg(&mut s.seed) < 0.33 {
                    x_dir *= -1.0;
                }
                let mut tx = s.px + x_dir * lcg_range(
                    &mut s.seed,
                    SPACE_BLACKHOLE_TELEPORT_X_OFFSET_MIN,
                    SPACE_BLACKHOLE_TELEPORT_X_OFFSET_MAX,
                );
                let min_dx = VW * 0.15;
                if (tx - s.px).abs() < min_dx {
                    tx = s.px + x_dir * min_dx;
                }

                let visible_w = VW;
                let visible_h = VH;
                let cam_x = tx - visible_w * 0.5;
                let cam_y = safe_y - visible_h * 0.5 - SPACE_CAM_Y_LEAD;

                s.px = tx;
                s.py = safe_y;
                s.vx *= 0.72;
                s.vy *= 0.72;
                s.space_cam_y = cam_y;
                s.space_orbit_locked_planet.clear();
                s.space_orbit_speed = 0.0;
                for (id, remaining, active) in &mut s.space_gwell_timers {
                    if id == &hit_id {
                        *active = false;
                        *remaining = GWELL_OFF_TICKS;
                    }
                }
                if !s.space_bh_teleport_fx.iter().any(|(id, _, _)| id == &hit_id) {
                    s.space_bh_teleport_fx.push((hit_id.clone(), SPACE_BLACKHOLE_TELEPORT_BLUE_TICKS, 0));
                }
                let mut out_vx = s.vx;
                let mut out_vy = s.vy;
                let speed = (out_vx * out_vx + out_vy * out_vy).sqrt().clamp(7.5, 18.0);
                let mut best: Option<(f32, f32, f32)> = None;
                for pid in &s.space_planet_live {
                    let Some(p) = c.get_game_object(pid) else { continue; };
                    if !p.visible {
                        continue;
                    }
                    let pcx = p.position.0 + p.size.0 * 0.5;
                    let pcy = p.position.1 + p.size.1 * 0.5;
                    let dx = pcx - s.px;
                    let dy = pcy - s.py;
                    let d2 = dx * dx + dy * dy;
                    match best {
                        Some((bd2, _, _)) if d2 >= bd2 => {}
                        _ => best = Some((d2, dx, dy)),
                    }
                }
                if let Some((_d2, dx, dy)) = best {
                    let mag = (dx * dx + dy * dy).sqrt().max(0.001);
                    out_vx = dx / mag * speed;
                    out_vy = dy / mag * speed;
                    s.vx = out_vx;
                    s.vy = out_vy;
                }
                (s.px, s.py, out_vx, out_vy, cam_x, cam_y)
            };

            let visual_r = blackhole_visual_r(trigger_core_r);
            let d = visual_r * 2.0;
            if let Some(obj) = c.get_game_object_mut(&hit_id) {
                obj.position = (tx - visual_r, ty - visual_r);
                obj.size = (d, d);
                obj.planet_radius = None;
                obj.visible = true;
                obj.set_animation(wormhole2_template());
            }
            if let Some(player) = c.get_game_object_mut("player") {
                player.position = (tx - PLAYER_R, ty - PLAYER_R);
                player.momentum = (nvx, nvy);
                player.visible = true;
            }
            if let Some(cam) = c.camera_mut() {
                cam.position.0 = cam_x;
                cam.position.1 = cam_y;
                cam.flash_with(
                    Color(C_GWELL_TELEPORT.0, C_GWELL_TELEPORT.1, C_GWELL_TELEPORT.2, 120),
                    0.35,
                    FlashMode::Pulse,
                    FlashEase::Sharp,
                    0.95,
                    0.0,
                );
            }
        }
    }

    let (to_dormant, to_clear) = {
        let mut s = st.lock().unwrap();
        let mut dormant: Vec<String> = Vec::new();
        let mut clear: Vec<String> = Vec::new();
        for (id, ticks, phase) in &mut s.space_bh_teleport_fx {
            if *ticks > 0 {
                *ticks -= 1;
            }
            if *ticks == 0 {
                if *phase == 0 {
                    *phase = 1;
                    *ticks = SPACE_BLACKHOLE_TELEPORT_DORMANT_TICKS;
                    dormant.push(id.clone());
                } else {
                    clear.push(id.clone());
                }
            }
        }
        if !clear.is_empty() {
            s.space_bh_teleport_fx.retain(|(id, _, _)| !clear.contains(id));
            s.space_blackhole_live.retain(|id| !clear.contains(id));
            s.space_blackhole_data.retain(|(id, _, _)| !clear.contains(id));
            s.space_gwell_timers.retain(|(id, _, _)| !clear.contains(id));
            for id in &clear {
                s.space_blackhole_free.push(id.clone());
            }
        }
        (dormant, clear)
    };

    for id in &to_dormant {
        if let Some(obj) = c.get_game_object_mut(id) {
            obj.planet_radius = None;
            obj.set_animation(wormhole2_template());
        }
    }

    for id in &to_clear {
        if let Some(obj) = c.get_game_object_mut(id) {
            obj.visible = false;
            obj.planet_radius = None;
            obj.position = (-12000.0, -12000.0);
        }
    }
}

fn tick_space_left_boundary_teleport(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let cam_left = c.camera().map(|cam| cam.position.0).unwrap_or(f32::NEG_INFINITY);
    let (hooked, stasis, px, entry_px) = {
        let s = st.lock().unwrap();
        (s.hooked, s.space_stasis_active, s.px, s.space_entry_px)
    };
    if hooked || stasis {
        return;
    }

    let left_limit = entry_px - SPACE_LEFT_BOUNDARY_MARGIN;
    let fully_off_left = px + PLAYER_R < cam_left;
    if px >= left_limit || !fully_off_left {
        return;
    }

    let (tx, ty, nvx, nvy, cam_x, cam_y, marker_spawn) = {
        let mut s = st.lock().unwrap();
        let kill_y = solar_kill_y(&s);
        let y_min = kill_y + SPACE_BLACKHOLE_TELEPORT_SAFE_FROM_SUN;
        let y_max = SPACE_RETURN_Y - SPACE_BLACKHOLE_TELEPORT_SAFE_FROM_RETURN;

        let tx = entry_px + lcg_range(&mut s.seed, SPACE_LEFT_TELEPORT_X_MIN, SPACE_LEFT_TELEPORT_X_MAX);
        let safe_y = if y_max > y_min {
            lcg_range(&mut s.seed, y_min, y_max)
        } else {
            (y_min + y_max) * 0.5
        };

        s.px = tx;
        s.py = safe_y;
        s.space_orbit_locked_planet.clear();
        s.space_orbit_speed = 0.0;

        let mut out_vx = s.vx;
        let mut out_vy = s.vy;
        let speed = (out_vx * out_vx + out_vy * out_vy).sqrt().clamp(8.0, 18.0);
        let mut best: Option<(f32, f32, f32)> = None;
        for pid in &s.space_planet_live {
            let Some(p) = c.get_game_object(pid) else { continue; };
            if !p.visible {
                continue;
            }
            let pcx = p.position.0 + p.size.0 * 0.5;
            let pcy = p.position.1 + p.size.1 * 0.5;
            let dx = pcx - s.px;
            let dy = pcy - s.py;
            let d2 = dx * dx + dy * dy;
            match best {
                Some((bd2, _, _)) if d2 >= bd2 => {}
                _ => best = Some((d2, dx, dy)),
            }
        }
        if let Some((_d2, dx, dy)) = best {
            let mag = (dx * dx + dy * dy).sqrt().max(0.001);
            out_vx = dx / mag * speed;
            out_vy = dy / mag * speed;
            s.vx = out_vx;
            s.vy = out_vy;
        }

        let visible_w = VW;
        let visible_h = VH;
        let cam_x = tx - visible_w * 0.5;
        let cam_y = safe_y - visible_h * 0.5 - SPACE_CAM_Y_LEAD;
        s.space_cam_y = cam_y;

        let marker_spawn = if let Some(mid) = s.space_blackhole_free.pop() {
            let core_r = lcg_range(&mut s.seed, SPACE_BLACKHOLE_RADIUS_MIN, SPACE_BLACKHOLE_RADIUS_MAX);
            s.space_blackhole_live.push(mid.clone());
            s.space_blackhole_data.push((mid.clone(), core_r, SPACE_BLACKHOLE_GRAV_STRENGTH));
            s.space_gwell_timers.push((mid.clone(), SPACE_BLACKHOLE_TELEPORT_DORMANT_TICKS, false));
            s.space_bh_teleport_fx.push((mid.clone(), SPACE_BLACKHOLE_TELEPORT_BLUE_TICKS, 0));
            Some((mid, core_r))
        } else {
            None
        };

        (s.px, s.py, out_vx, out_vy, cam_x, cam_y, marker_spawn)
    };

    if let Some((marker_id, core_r)) = marker_spawn {
        let visual_r = blackhole_visual_r(core_r);
        let d = visual_r * 2.0;
        if let Some(obj) = c.get_game_object_mut(&marker_id) {
            obj.position = (tx - visual_r, ty - visual_r);
            obj.size = (d, d);
            obj.planet_radius = None;
            obj.visible = true;
            obj.set_image(Image { recolor: None, shape: ShapeType::Ellipse(0.0, (d, d), 0.0), image: gwell_ring_cached(visual_r, C_GWELL_TELEPORT.0, C_GWELL_TELEPORT.1, C_GWELL_TELEPORT.2, GWELL_RING_COUNT, 220.0), color: None });
        }
    }

    if let Some(player) = c.get_game_object_mut("player") {
        player.position = (tx - PLAYER_R, ty - PLAYER_R);
        player.momentum = (nvx, nvy);
        player.visible = true;
    }
    if let Some(cam) = c.camera_mut() {
        cam.position.0 = cam_x;
        cam.position.1 = cam_y;
        cam.flash_with(
            Color(140, 210, 255, 120),
            0.30,
            FlashMode::Pulse,
            FlashEase::Sharp,
            0.92,
            0.0,
        );
    }
}

/// Right-edge wormhole wrap mirroring the left-boundary teleport. Keeps the
/// special space zone bounded so a player can't drift into unmapped/boss
/// territory while exploring, while still allowing a huge explorable area.
fn tick_space_right_boundary_teleport(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let cam_left = c.camera().map(|cam| cam.position.0).unwrap_or(f32::NEG_INFINITY);
    let (hooked, stasis, px, entry_px) = {
        let s = st.lock().unwrap();
        (s.hooked, s.space_stasis_active, s.px, s.space_entry_px)
    };
    if hooked || stasis {
        return;
    }

    let right_limit = entry_px + SPACE_RIGHT_BOUNDARY_MARGIN;
    let cam_right = cam_left + VW;
    let fully_off_right = px - PLAYER_R > cam_right;
    if px <= right_limit || !fully_off_right {
        return;
    }

    let (tx, ty, nvx, nvy, cam_x, cam_y, marker_spawn) = {
        let mut s = st.lock().unwrap();
        let kill_y = solar_kill_y(&s);
        let y_min = kill_y + SPACE_BLACKHOLE_TELEPORT_SAFE_FROM_SUN;
        let y_max = SPACE_RETURN_Y - SPACE_BLACKHOLE_TELEPORT_SAFE_FROM_RETURN;

        let tx = entry_px + lcg_range(&mut s.seed, SPACE_RIGHT_TELEPORT_X_MIN, SPACE_RIGHT_TELEPORT_X_MAX);
        let safe_y = if y_max > y_min {
            lcg_range(&mut s.seed, y_min, y_max)
        } else {
            (y_min + y_max) * 0.5
        };

        s.px = tx;
        s.py = safe_y;
        s.space_orbit_locked_planet.clear();
        s.space_orbit_speed = 0.0;

        let mut out_vx = s.vx;
        let mut out_vy = s.vy;
        let speed = (out_vx * out_vx + out_vy * out_vy).sqrt().clamp(8.0, 18.0);
        let mut best: Option<(f32, f32, f32)> = None;
        for pid in &s.space_planet_live {
            let Some(p) = c.get_game_object(pid) else { continue; };
            if !p.visible {
                continue;
            }
            let pcx = p.position.0 + p.size.0 * 0.5;
            let pcy = p.position.1 + p.size.1 * 0.5;
            let dx = pcx - s.px;
            let dy = pcy - s.py;
            let d2 = dx * dx + dy * dy;
            match best {
                Some((bd2, _, _)) if d2 >= bd2 => {}
                _ => best = Some((d2, dx, dy)),
            }
        }
        if let Some((_d2, dx, dy)) = best {
            let mag = (dx * dx + dy * dy).sqrt().max(0.001);
            out_vx = dx / mag * speed;
            out_vy = dy / mag * speed;
            s.vx = out_vx;
            s.vy = out_vy;
        }

        let cam_x = tx - VW * 0.5;
        let cam_y = safe_y - VH * 0.5 - SPACE_CAM_Y_LEAD;
        s.space_cam_y = cam_y;

        let marker_spawn = if let Some(mid) = s.space_blackhole_free.pop() {
            let core_r = lcg_range(&mut s.seed, SPACE_BLACKHOLE_RADIUS_MIN, SPACE_BLACKHOLE_RADIUS_MAX);
            s.space_blackhole_live.push(mid.clone());
            s.space_blackhole_data.push((mid.clone(), core_r, SPACE_BLACKHOLE_GRAV_STRENGTH));
            s.space_gwell_timers.push((mid.clone(), SPACE_BLACKHOLE_TELEPORT_DORMANT_TICKS, false));
            s.space_bh_teleport_fx.push((mid.clone(), SPACE_BLACKHOLE_TELEPORT_BLUE_TICKS, 0));
            Some((mid, core_r))
        } else {
            None
        };

        (s.px, s.py, out_vx, out_vy, cam_x, cam_y, marker_spawn)
    };

    if let Some((marker_id, core_r)) = marker_spawn {
        let visual_r = blackhole_visual_r(core_r);
        let d = visual_r * 2.0;
        if let Some(obj) = c.get_game_object_mut(&marker_id) {
            obj.position = (tx - visual_r, ty - visual_r);
            obj.size = (d, d);
            obj.planet_radius = None;
            obj.visible = true;
            obj.set_image(Image { recolor: None, shape: ShapeType::Ellipse(0.0, (d, d), 0.0), image: gwell_ring_cached(visual_r, C_GWELL_TELEPORT.0, C_GWELL_TELEPORT.1, C_GWELL_TELEPORT.2, GWELL_RING_COUNT, 220.0), color: None });
        }
    }

    if let Some(player) = c.get_game_object_mut("player") {
        player.position = (tx - PLAYER_R, ty - PLAYER_R);
        player.momentum = (nvx, nvy);
        player.visible = true;
    }
    if let Some(cam) = c.camera_mut() {
        cam.position.0 = cam_x;
        cam.position.1 = cam_y;
        cam.flash_with(
            Color(140, 210, 255, 120),
            0.30,
            FlashMode::Pulse,
            FlashEase::Sharp,
            0.92,
            0.0,
        );
    }
}

// ── Spawn: space asteroids ────────────────────────────────────────────────────

fn spawn_space_asteroids(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let mut spawned = 0usize;
    while spawned < SPACE_ASTEROID_SPAWN_BUDGET
        && !s.space_asteroid_free.is_empty()
        && s.space_asteroid_rightmost < s.px + GEN_AHEAD
    {
        let gap   = lcg_range(&mut s.seed, SPACE_ASTEROID_GAP_MIN, SPACE_ASTEROID_GAP_MAX);
        let x     = s.space_asteroid_rightmost + gap;
        let large = lcg(&mut s.seed) < 0.4;
        let y     = if large {
            lcg_range(&mut s.seed, SPACE_ASTEROID_Y_FAR_MIN, SPACE_ASTEROID_Y_FAR_MAX)
        } else {
            lcg_range(&mut s.seed, SPACE_ASTEROID_Y_NEAR_MIN, SPACE_ASTEROID_Y_NEAR_MAX)
        };
        let size  = lcg_range(&mut s.seed, SPACE_ASTEROID_SIZE_MIN, SPACE_ASTEROID_SIZE_MAX);
        let drift_vx = lcg_range(&mut s.seed, SPACE_ASTEROID_VX_MIN, SPACE_ASTEROID_VX_MAX);
        let drift_vy = lcg_range(&mut s.seed, SPACE_ASTEROID_VY_MIN, SPACE_ASTEROID_VY_MAX);
        let rot_mom  = (lcg(&mut s.seed) - 0.5) * 0.02; // gentle spin

        let Some(id) = s.space_asteroid_free.pop() else { break; };
        s.space_asteroid_live.push(id.clone());
        s.space_asteroid_rightmost = x;
        spawned += 1;
        drop(s);

        if let Some(obj) = c.get_game_object_mut(&id) {
            obj.position          = (x, y);
            obj.size              = (size, size);
            obj.momentum          = (drift_vx, drift_vy);
            obj.rotation_momentum = rot_mom;
            obj.gravity           = 0.0;
            obj.visible           = true;
            // Size is set above; the brownish-red tinted AnimatedSprite (set in bootstrap)
            // uses obj.size for its display dimensions — no set_image needed.
        }

        s = st.lock().unwrap();
    }
}

// ── Spawn: isolated space red coins ──────────────────────────────────────────

fn spawn_space_red_coins(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    // Only spawn isolated red coins if no recent planet spawned them.
    // We gate on a low probability roll per tick to keep them rare.
    // Actual heavy red-coin spawn happens in spawn_space_planets (coin arcs).
    // Here we add the occasional lonely red coin in open space.
    let roll = lcg(&mut s.seed);
    if roll > 0.004 { return; } // ~0.4% per tick = one every ~25 sec at 60fps

    let kind = if lcg(&mut s.seed) < 0.35 {
        SPACE_COIN_KIND_CAT_RED
    } else {
        SPACE_COIN_KIND_CAT_BLUE
    };
    let picked = if kind == SPACE_COIN_KIND_CAT_RED {
        s.space_red_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT_RED))
    } else {
        s.space_blue_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT_BLUE))
    }
    .or_else(|| s.space_blue_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT_BLUE)))
    .or_else(|| s.space_red_coin_free.pop().map(|id| (id, SPACE_COIN_KIND_CAT_RED)));
    let Some((id, picked_kind)) = picked else { return; };

    let x = s.px + GEN_AHEAD * (0.6 + lcg(&mut s.seed) * 0.4);
    let y = lcg_range(&mut s.seed, SPACE_PLANET_Y_MIN, SPACE_PLANET_Y_MAX);
    if picked_kind == SPACE_COIN_KIND_CAT_RED {
        s.space_red_coin_live.push(id.clone());
    } else {
        s.space_blue_coin_live.push(id.clone());
    }
    drop(s);

    if let Some(obj) = c.get_game_object_mut(&id) {
        obj.position = (x - SPACE_RED_COIN_R, y - SPACE_RED_COIN_R);
        obj.size     = (SPACE_RED_COIN_R * 2.0, SPACE_RED_COIN_R * 2.0);
        obj.visible  = true;
        reset_coin_anim_frame(obj, 0);
    }
}

// ── Culling ───────────────────────────────────────────────────────────────────

fn tick_space_culling(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    cull_space_hooks(c, st);
    cull_space_planets(c, st);
    cull_space_coins(c, st);
    cull_space_blue_coins(c, st);
    cull_space_red_coins(c, st);
    cull_space_blackholes(c, st);
    cull_space_asteroids(c, st);
}

fn cull_space_hooks(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let cutoff = s.px - VW * 1.5;
    let to_remove: Vec<String> = s.space_hook_live.iter()
        .filter(|n| c.get_game_object(n).map(|o| o.position.0 + HOOK_ARTIFACT_R * 2.0 < cutoff).unwrap_or(true))
        .cloned().collect();
    for name in &to_remove {
        if let Some(obj) = c.get_game_object_mut(name) {
            obj.visible = false;
            obj.position = (-9000.0, -9000.0);
        }
    }
    let active_culled = s.hooked && to_remove.iter().any(|n| *n == s.active_hook);
    s.space_hook_live.retain(|n| !to_remove.contains(n));
    for name in to_remove { s.space_hook_free.push(name); }
    if active_culled {
        let gdir   = s.gravity_dir;
        let gscale = SPACE_GRAVITY_SCALE;
        s.hooked       = false;
        s.active_hook  = String::new();
        drop(s);
        c.run(Action::Hide { target: Target::name("rope") });
        if let Some(obj) = c.get_game_object_mut("player") {
            obj.gravity = GRAVITY * gscale * gdir;
        }
    }
}

fn cull_space_planets(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let cutoff = s.px - VW * 2.0;
    let to_remove: Vec<String> = s.space_planet_live.iter()
        .filter(|n| c.get_game_object(n).map(|o| o.position.0 + o.size.0 < cutoff).unwrap_or(true))
        .cloned().collect();
    for name in &to_remove {
        if let Some(obj) = c.get_game_object_mut(name) {
            obj.visible = false;
            obj.planet_radius = None;
            obj.position = (-12000.0, -12000.0);
        }
    }
    s.space_planet_live.retain(|n| !to_remove.contains(n));
    s.space_planet_data.retain(|(n, _, _)| !to_remove.contains(n));
    for name in to_remove { s.space_planet_free.push(name); }
}

fn cull_space_coin_pool(c: &mut Canvas, live: &mut Vec<String>, free: &mut Vec<String>, coin_r: f32, cutoff: f32) {
    let to_remove: Vec<String> = live.iter()
        .filter(|n| c.get_game_object(n).map(|o| o.position.0 + coin_r * 2.0 < cutoff).unwrap_or(true))
        .cloned().collect();
    for name in &to_remove {
        if let Some(obj) = c.get_game_object_mut(name) { obj.visible = false; obj.position = (-9500.0, -9500.0); }
    }
    live.retain(|n| !to_remove.contains(n));
    for name in to_remove { free.push(name); }
}

fn cull_space_coins(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut guard = st.lock().unwrap(); let cutoff = guard.px - VW * 1.5;
    let s: &mut State = &mut *guard;
    cull_space_coin_pool(c, &mut s.space_coin_live, &mut s.space_coin_free, SPACE_COIN_R, cutoff);
}

fn cull_space_blackholes(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let cutoff = s.px - VW * 2.0;
    let to_remove: Vec<String> = s.space_blackhole_live.iter()
        .filter(|n| c.get_game_object(n).map(|o| o.position.0 + o.size.0 < cutoff).unwrap_or(true))
        .cloned().collect();
    for name in &to_remove {
        if let Some(obj) = c.get_game_object_mut(name) { obj.visible = false; obj.planet_radius = None; obj.position = (-12000.0, -12000.0); }
    }
    s.space_blackhole_live.retain(|n| !to_remove.contains(n));
    s.space_blackhole_data.retain(|(n, _, _)| !to_remove.contains(n));
    s.space_gwell_timers.retain(|(id, _, _)| !to_remove.contains(id));
    s.space_bh_teleport_fx.retain(|(id, _, _)| !to_remove.contains(id));
    for name in to_remove { s.space_blackhole_free.push(name); }
}

fn cull_space_red_coins(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut guard = st.lock().unwrap(); let cutoff = guard.px - VW * 1.5;
    let s: &mut State = &mut *guard;
    cull_space_coin_pool(c, &mut s.space_red_coin_live, &mut s.space_red_coin_free, SPACE_RED_COIN_R, cutoff);
}

fn cull_space_blue_coins(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut guard = st.lock().unwrap(); let cutoff = guard.px - VW * 1.5;
    let s: &mut State = &mut *guard;
    cull_space_coin_pool(c, &mut s.space_blue_coin_live, &mut s.space_blue_coin_free, SPACE_RED_COIN_R, cutoff);
}

fn cull_space_asteroids(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let cutoff = s.px - VW * 2.0;
    let to_remove: Vec<String> = s.space_asteroid_live.iter()
        .filter(|n| c.get_game_object(n).map(|o| o.position.0 + o.size.0 < cutoff).unwrap_or(true))
        .cloned().collect();
    for name in &to_remove {
        if let Some(obj) = c.get_game_object_mut(name) { obj.visible = false; obj.momentum = (0.0, 0.0); obj.position = (-12000.0, -12000.0); }
    }
    s.space_asteroid_live.retain(|n| !to_remove.contains(n));
    for name in to_remove { s.space_asteroid_free.push(name); }
}

/// Return ALL space objects to their free pools and hide them. Used on exit.
fn cull_all_space_objects(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();

    for n in s.space_hook_live.drain(..).collect::<Vec<_>>() {
        if let Some(obj) = c.get_game_object_mut(&n) { obj.visible = false; obj.position = (-9000.0, -9000.0); }
        s.space_hook_free.push(n);
    }
    for n in s.space_planet_live.drain(..).collect::<Vec<_>>() {
        if let Some(obj) = c.get_game_object_mut(&n) { obj.visible = false; obj.planet_radius = None; obj.position = (-12000.0, -12000.0); }
        s.space_planet_free.push(n);
    }
    s.space_planet_data.clear();

    for n in s.space_coin_live.drain(..).collect::<Vec<_>>() {
        if let Some(obj) = c.get_game_object_mut(&n) { obj.visible = false; obj.position = (-9500.0, -9500.0); }
        s.space_coin_free.push(n);
    }
    for n in s.space_blackhole_live.drain(..).collect::<Vec<_>>() {
        if let Some(obj) = c.get_game_object_mut(&n) { obj.visible = false; obj.planet_radius = None; obj.position = (-12000.0, -12000.0); }
        s.space_blackhole_free.push(n);
    }
    s.space_blackhole_data.clear();
    s.space_gwell_timers.clear();
    s.space_bh_teleport_fx.clear();

    for n in s.space_red_coin_live.drain(..).collect::<Vec<_>>() {
        if let Some(obj) = c.get_game_object_mut(&n) { obj.visible = false; obj.position = (-9500.0, -9500.0); }
        s.space_red_coin_free.push(n);
    }
    for n in s.space_blue_coin_live.drain(..).collect::<Vec<_>>() {
        if let Some(obj) = c.get_game_object_mut(&n) { obj.visible = false; obj.position = (-9500.0, -9500.0); }
        s.space_blue_coin_free.push(n);
    }
    for n in s.space_asteroid_live.drain(..).collect::<Vec<_>>() {
        if let Some(obj) = c.get_game_object_mut(&n) { obj.visible = false; obj.momentum = (0.0, 0.0); obj.position = (-12000.0, -12000.0); }
        s.space_asteroid_free.push(n);
    }
    // Oxygen canisters must be culled on exit too, or one stays visible in the
    // normal area after returning from space.
    for n in s.space_oxygen_pickup_live.drain(..).collect::<Vec<_>>() {
        if let Some(obj) = c.get_game_object_mut(&n) { obj.visible = false; obj.position = (-9800.0, -9800.0); }
        s.space_oxygen_pickup_free.push(n);
    }
    for n in s.space_coin_spent.drain(..).collect::<Vec<_>>()     { s.space_coin_free.push(n); }
    for n in s.space_blue_coin_spent.drain(..).collect::<Vec<_>>() { s.space_blue_coin_free.push(n); }
    for n in s.space_red_coin_spent.drain(..).collect::<Vec<_>>()  { s.space_red_coin_free.push(n); }
}

// ── Space coin collection ─────────────────────────────────────────────────────

fn tick_space_coin_magnet(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (px, py) = {
        let s = st.lock().unwrap();
        (s.px, s.py)
    };
    let names: Vec<String> = {
        let s = st.lock().unwrap();
        let mut all = s.space_coin_live.clone();
        all.extend(s.space_blue_coin_live.iter().cloned());
        all.extend(s.space_red_coin_live.iter().cloned());
        all
    };
    for name in &names {
        if let Some(obj) = c.get_game_object_mut(name) {
            let r = obj.size.0 * 0.5;
            let cx = obj.position.0 + r;
            let cy = obj.position.1 + r;
            let dx = px - cx;
            let dy = py - cy;
            let dist_sq = dx * dx + dy * dy;
            if dist_sq < COIN_MAGNET_RADIUS * COIN_MAGNET_RADIUS {
                let dist = dist_sq.sqrt().max(1.0);
                let pull = (COIN_MAGNET_PULL * dist).min(dist);
                obj.position.0 += dx / dist * pull;
                obj.position.1 += dy / dist * pull;
            }
        }
    }
}

fn tick_space_coin_collect(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let live = s.space_coin_live.clone();
    let collected = find_collected_pickups(c, &live, SPACE_COIN_R * 2.0, SPACE_COIN_R * 2.0);

    let score_mult = if s.score_x2_timer > 0 { 2 } else { 1 };
    for name in &collected {
        let add = c
            .get_game_object(name)
            .map(score_for_space_coin_obj)
            .unwrap_or(SPACE_CATCOIN_SCORE);
        let add = add * score_mult;
        s.score = s.score.saturating_add(add);
        s.coin_count = s.coin_count.saturating_add(add); // bank: kept on voluntary exit
        s.space_coins_collected = s.space_coins_collected.saturating_add(add);
        s.space_coin_live.retain(|n| n != name);
        s.space_coin_spent.push(name.clone()); // won't respawn until next space entry
    }
    drop(s);

    for name in &collected {
        if let Some(obj) = c.get_game_object_mut(name) {
            obj.visible = false;
            obj.position = (-9500.0, -9500.0);
        }
        // Gold flash per collect
        if let Some(cam) = c.camera_mut() {
            cam.flash_with(Color(255, 220, 80, 60), 0.25, FlashMode::Pulse, FlashEase::Sharp, 0.9, 0.0);
        }
    }

    if !collected.is_empty() {
        c.play_sound_bytes_with(
            crate::constants::ASSET_COIN_SFX_2,
            SoundOptions::new().volume(sfx_vol(c, 0.28)),
        );
    }

    // ── Red coin collection ───────────────────────────────────────────────────
    {
        let mut s = st.lock().unwrap();
        let blue_live = s.space_blue_coin_live.clone();
        let blue_collected = find_collected_pickups(c, &blue_live, SPACE_RED_COIN_R * 2.0, SPACE_RED_COIN_R * 2.0);

        let score_mult = if s.score_x2_timer > 0 { 2 } else { 1 };
        for name in &blue_collected {
            let add = c
                .get_game_object(name)
                .map(score_for_space_coin_obj)
                .unwrap_or(SPACE_CATCOIN_BLUE_SCORE);
            let add = add * score_mult;
            s.score = s.score.saturating_add(add);
            s.coin_count = s.coin_count.saturating_add(add); // bank
            s.space_coins_collected = s.space_coins_collected.saturating_add(add);
            s.space_blue_coin_live.retain(|n| n != name);
            s.space_blue_coin_spent.push(name.clone());
        }

        let live = s.space_red_coin_live.clone();
        let red_collected = find_collected_pickups(c, &live, SPACE_RED_COIN_R * 2.0, SPACE_RED_COIN_R * 2.0);
        for name in &red_collected {
            let add = c
                .get_game_object(name)
                .map(score_for_space_coin_obj)
                .unwrap_or(SPACE_CATCOIN_BLUE_SCORE);
            let add = add * score_mult;
            s.score = s.score.saturating_add(add);
            s.coin_count = s.coin_count.saturating_add(add); // bank
            s.space_coins_collected = s.space_coins_collected.saturating_add(add);
            s.space_red_coin_live.retain(|n| n != name);
            s.space_red_coin_spent.push(name.clone()); // won't respawn until next space entry
        }
        drop(s);

        for name in &blue_collected {
            if let Some(obj) = c.get_game_object_mut(name) {
                obj.visible = false;
                obj.position = (-9500.0, -9500.0);
            }
            if let Some(cam) = c.camera_mut() {
                cam.flash_with(Color(90, 180, 255, 100), 0.3, FlashMode::Pulse, FlashEase::Sharp, 0.85, 0.0);
            }
        }

        for name in &red_collected {
            if let Some(obj) = c.get_game_object_mut(name) {
                obj.visible = false;
                obj.position = (-9500.0, -9500.0);
            }
            if let Some(cam) = c.camera_mut() {
                cam.flash_with(Color(255, 80, 20, 100), 0.3, FlashMode::Pulse, FlashEase::Sharp, 0.9, 0.0);
            }
        }
        if !blue_collected.is_empty() || !red_collected.is_empty() {
            c.play_sound_bytes_with(
                crate::constants::ASSET_COIN_SFX_2,
                SoundOptions::new().volume(sfx_vol(c, 0.45)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PlanetPulse;
    use quartz::{Color, GameObject, GlowConfig, Image, ShapeType};

    fn planet(visual_r: f32) -> GameObject {
        let (mut ctx, _rx) = prism::Context::new();
        let img = crate::images::planet_img_cached(visual_r, visual_r, 90, 160, 255);
        let d = visual_r * 2.0;
        let mut planet = GameObject::new_rect(
            &mut ctx, "sp_planet_test".into(),
            Some(Image { recolor: None, shape: ShapeType::Ellipse(0.0, (d, d), 0.0), image: img, color: None }),
            (d, d), (0.0, 0.0), vec![], (0.0, 0.0), (1.0, 1.0), 0.0,
        );
        planet.set_glow(GlowConfig { color: Color(90, 160, 255, 55), width: 18.0 });
        planet
    }

    fn glow_colour(planet: &GameObject) -> Color {
        planet.highlight.as_ref().and_then(|h| h.glow.as_ref()).map(|g| g.color).expect("planet has a glow")
    }

    /// A planet that skips the pulse's unchanged ticks draws the same halo, in the same colour,
    /// on every tick as one that sets its glow every tick.
    #[test]
    fn pulse_skips_only_ticks_that_draw_the_same() {
        for visual_r in [61.3f32, 140.0, 233.7] {
            let mut every_tick = planet(visual_r);
            let mut skipping = planet(visual_r);
            let mut rebuilds = 0;
            for frame in 0..800 {
                let glow = PlanetPulse::glow_at(frame);
                every_tick.set_glow(glow.clone());
                let width_before = skipping.highlight.as_ref().and_then(|h| h.glow.as_ref()).map(|g| g.width);
                PlanetPulse::apply(&mut skipping, &glow);
                let width_after = skipping.highlight.as_ref().and_then(|h| h.glow.as_ref()).map(|g| g.width);
                if width_before != width_after { rebuilds += 1; }
                let (drawn, expected) = (skipping.glow_image_for_test(), every_tick.glow_image_for_test());
                assert!(drawn.is_some() && expected.is_some(), "planet glows follow the outline");
                assert!(std::sync::Arc::ptr_eq(&drawn.unwrap(), &expected.unwrap()), "same halo at r {visual_r} frame {frame}");
                assert_eq!(glow_colour(&skipping), glow_colour(&every_tick), "same colour at r {visual_r} frame {frame}");
                assert_eq!(skipping.glow_shape_for_test(), every_tick.glow_shape_for_test());
            }
            assert!(rebuilds < 200, "pulse rebuilt the glow {rebuilds} times in 800 ticks at r {visual_r}");
        }
    }
}
