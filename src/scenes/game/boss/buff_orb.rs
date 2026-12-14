// ── boss/buff_orb.rs — the boss-fight power-up ───────────────────────────────
//
// The buff used to be the KEY to every fight: only a player who had tethered
// a buff node could damage a boss. Now any touch on an open weak point lands
// (`common::strike_damage`), and the buff is a reward you pick up: a glowing
// orb that floats in the arena, drifts to you once you are close, and on
// touch shields you (`BUFF_ABSORB_MAX` boss hits) for `BUFF_DURATION_TICKS`.
//
// One orb at a time. It first appears `BOSS_ORB_FIRST_DELAY` into the fight,
// and again `BOSS_ORB_RESPAWN` after a buff has run out — never while one is
// still up, so it cannot be chained.
//
// Its state is canvas vars (the fight's other HUD-side bits live there too),
// all set when the scene is built.

use quartz::*;
use std::sync::{Arc, Mutex};

use crate::constants::*;
use crate::state::*;

pub(crate) const ORB_ID: &str = "boss_buff_orb";
const V_LIVE: &str = "boss_orb_live";
const V_WAIT: &str = "boss_orb_wait";
const V_X: &str = "boss_orb_x";
const V_Y: &str = "boss_orb_y";
const V_SEED: &str = "boss_orb_seed";

/// The orb's object, for the scene builder (hidden).
pub(crate) fn orb_object(ctx: &mut Context) -> GameObject {
    let d = BOSS_ORB_D;
    let mut o = GameObject::new_rect(ctx, ORB_ID.into(),
        Some(Image { recolor: None,
            shape: ShapeType::Ellipse(0.0, (d, d), 0.0),
            image: crate::images::circle_cached((d * 0.5) as u32, C_BUFF_HOOK.0, C_BUFF_HOOK.1, C_BUFF_HOOK.2),
            color: None,
        }),
        (d, d), (-9000.0, -9000.0), vec![], (0.0, 0.0), (1.0, 1.0), 0.0);
    o.visible = false;
    o.gravity = 0.0;
    // Over the arena dressing, with the nodes (under the player).
    o.layer = 30;
    o
}

/// The scene's vars for the orb, at their resting values.
pub(crate) fn init_vars(c: &mut Canvas) {
    c.set_var(V_LIVE, false);
    c.set_var(V_WAIT, BOSS_ORB_FIRST_DELAY as i32);
    c.set_var(V_X, 0.0f32);
    c.set_var(V_Y, 0.0f32);
    c.set_var(V_SEED, 0i32);
}

fn hide(c: &mut Canvas) {
    if c.get_game_object(ORB_ID).is_some_and(|o| o.visible) {
        c.clear_effect(ORB_ID);
        if let Some(o) = c.get_game_object_mut(ORB_ID) { o.visible = false; }
    }
    c.set_var(V_LIVE, false);
}

/// A small deterministic hash in 0..1 (where the next orb appears).
fn unit(seed: i32, salt: u32) -> f32 {
    let mut h = (seed as u32).wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

pub(crate) fn tick_buff_orb(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (fighting, buffed, px, py, ticks) = {
        let s = st.lock().unwrap();
        (s.boss_active && s.boss_spawned && !s.boss_stasis_active && s.boss_hp > 0 && !s.dead,
         s.buff_active(), s.px, s.py, s.ticks)
    };
    if !fighting {
        hide(c);
        c.set_var(V_WAIT, BOSS_ORB_FIRST_DELAY as i32);
        return;
    }

    if !c.get_bool(V_LIVE) {
        // The clock only runs with no buff up: the next orb comes a while
        // AFTER the last buff ends.
        if buffed { return; }
        let wait = c.get_i32(V_WAIT) - 1;
        c.set_var(V_WAIT, wait);
        if wait > 0 { return; }
        // Appear somewhere in the arena's node field, away from the walls.
        let seed = c.get_i32(V_SEED) + 1;
        c.set_var(V_SEED, seed);
        let (zx1, zx2) = super::arena::arena_bounds(c);
        let x = zx1 + (zx2 - zx1) * (0.15 + 0.70 * unit(seed, 1));
        let y = BOSS_ARENA_NODE_Y_TOP - BOSS_ARENA_PLAY_H * (0.15 + 0.70 * unit(seed, 2));
        c.set_var(V_X, x);
        c.set_var(V_Y, y);
        c.set_var(V_LIVE, true);
        if std::env::var("BOSS_ORB_LOG").is_ok() { eprintln!("orb: appears at ({x:.0}, {y:.0}) tick {ticks}"); }
    }

    // Live: drifts to the player once they are near, otherwise bobs in place.
    let (mut x, mut y) = (c.get_f32(V_X), c.get_f32(V_Y));
    let (dx, dy) = (px - x, py - y);
    let d = (dx * dx + dy * dy).sqrt();
    if d < PLAYER_R + BOSS_ORB_D * 0.5 {
        // Collected: the same buff the buff node gave.
        {
            let mut s = st.lock().unwrap();
            s.player_buff = 1;
            s.buff_timer = (BUFF_DURATION_TICKS as f32 * s.perk_buff_mult) as u32;
            s.buff_hit_flash = 0;
            s.buff_absorbs = BUFF_ABSORB_MAX;
            s.run_stats.powerups += 1;
        }
        if std::env::var("BOSS_ORB_LOG").is_ok() { eprintln!("orb: collected tick {ticks}"); }
        hide(c);
        c.set_var(V_WAIT, BOSS_ORB_RESPAWN as i32);
        let vol = crate::scenes::game::helpers::sfx_vol(c, 0.3);
        c.play_sound_bytes_with(ASSET_COIN_SFX_2, SoundOptions::new().volume(vol));
        return;
    }
    if d < BOSS_ORB_MAGNET_R {
        let pull = BOSS_ORB_MAGNET_SPEED + (BOSS_ORB_MAGNET_R - d) * 0.06;
        let step = pull.min(BOSS_ORB_MAGNET_MAX).min(d);
        x += dx / d * step;
        y += dy / d * step;
        c.set_var(V_X, x);
        c.set_var(V_Y, y);
    }
    let bob = (ticks as f32 * 0.06).sin() * 18.0;
    if let Some(o) = c.get_game_object_mut(ORB_ID) {
        o.position = (x - BOSS_ORB_D * 0.5, y + bob - BOSS_ORB_D * 0.5);
        o.visible = true;
    }
    // The same electricity the buff nodes wore, so it reads as the power-up.
    let (r, g, b, a) = BUFF_NODE_FX_TINT;
    c.attach_effect(
        ORB_ID,
        Effect::Animated { flags: VfxFlags::ELECTRICITY, alpha: a },
        EffectColor::linear(r, g, b),
        (BOSS_ORB_D * 1.8, BOSS_ORB_D * 1.8),
    );
}
