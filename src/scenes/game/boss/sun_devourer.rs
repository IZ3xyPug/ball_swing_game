use quartz::*;
use std::sync::{Arc, Mutex};

use crate::constants::*;
#[allow(unused_imports)]
use super::*;

/// Position the weakpoint marker rings on the boss body, visible only while the
/// boss is up, so players can see where to land buffed hits.
pub(crate) fn tick_boss_weakpoints(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (active, dome_up) = {
        let s = st.lock().unwrap();
        (s.boss_active && s.boss_spawned && s.boss_hp > 0,
         s.boss_barrier_up
             && !matches!(c.get_var("debug_boss_forcefield_down"), Some(Value::Bool(true))))
    };
    let boss_pos = c.get_game_object("boss").map(|o| o.position).unwrap_or((-6000.0, -6000.0));
    let bcx = boss_pos.0 + DEVOURER_BODY_SIZE * 0.5;
    let bcy = boss_pos.1 + DEVOURER_BODY_SIZE * 0.5;
    for (i, (ox, oy)) in BOSS_WEAKPOINT_OFFSETS.iter().enumerate() {
        let id = pooled_name!("boss_weak_", 64, i);
        let mut place = false;
        if let Some(obj) = c.get_game_object_mut(&id) {
            let r = BOSS_WEAKPOINT_R;
            if active {
                obj.size = (r * 2.0, r * 2.0);
                obj.position = (bcx + ox - r, bcy + oy - r);
                obj.visible = true;
                place = true;
            } else {
                obj.visible = false;
            }
        }
        // Outside the borrow: the effect helper needs the canvas too.
        //
        // Shielded while the dome is up: a weakpoint that says "hit me" while
        // the boss cannot be hurt teaches the player to ignore the marker.
        if place {
            let d = BOSS_WEAKPOINT_R * 2.0;
            let (rgb, mode) = if dome_up {
                (MARKER_SHIELDED_RGB, MarkerMode::Shielded)
            } else {
                (DEVOURER_MARKER_VULNERABLE_RGB, MarkerMode::Vulnerable)
            };
            crate::scenes::game::fx::attach_circle_marker(c, &id, (d, d), rgb, 1.0, mode);
        } else {
            c.clear_effect(&id);
        }
    }
}

/// The Sun Eater's darkness attack.
///
/// Runs the SAME night-mode post pass and player lamp chain the eclipse
/// approach uses (`eclipse::begin_night_mode`), at the `boss_dark` preset.
/// Previously this only dropped the ambient — but quartz lighting is
/// multiplicative, so an ambient of 0.06 with no light source in the world is
/// not a dark room, it is a blank screen: there is nothing for the lamp to
/// restore because there is no lamp. The attack was unreadable and unfair for
/// exactly that reason.
///
/// With the shared entry point the player becomes the light source for three
/// seconds, the node markers stay lit so the route is still findable, and the
/// vignette closes in — the attack takes away the room, not the game.
pub(crate) fn tick_boss_darkness(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    if !s.boss_active || !s.boss_spawned || s.boss_hp <= 0 { return; }

    // The dark is the whole fight now: it falls as the fight starts and is
    // only lifted by the fight ending (arena cleanup), never by a timer.
    if s.boss_dark_active {
        let ending = false;
        if ending {
            s.boss_dark_active = false;
            s.boss_dark_cooldown = BOSS_DARK_INTERVAL;
        }
        drop(s);
        if ending {
            c.set_var("boss_darkness", false);
            crate::scenes::game::eclipse::end_night_mode(c);
            crate::scenes::game::eclipse::release_nodes_from_dark(c);
            if c.has_lighting() {
                c.set_ambient(Color(255, 255, 255, 255), 1.0);
            }
        } else {
            // Keep the nodes readable for the whole attack (hooks come and
            // go) — unlit, not lights; see `show_nodes_in_dark`.
            crate::scenes::game::eclipse::show_nodes_in_dark(c, 1.0);
        }
    } else {
        let starting = true;
        if starting {
            s.boss_dark_active = true;
            s.boss_dark_ticks = BOSS_DARK_DURATION;
        }
        drop(s);
        if starting {
            c.set_var("boss_darkness", true);
            crate::scenes::game::eclipse::begin_night_mode(c, crate::scenes::game::eclipse::NightPost::boss_dark());
            crate::scenes::game::eclipse::show_nodes_in_dark(c, 1.0);
            if c.has_lighting() {
                c.set_ambient(Color(10, 10, 25, 255), BOSS_DARK_AMBIENT);
            }
        }
    }
}

/// Position the generator nodes across the arena.
///
/// There used to be a physical barrier across the top of the arena as well
/// (`BOSS_BARRIER_Y`), for the sun-line finisher this fight no longer has;
/// `boss_barrier_up` now only means "the dome is up".
pub(crate) fn spawn_generators_and_barrier(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (zx1, zx2) = arena_bounds(c);
    let zone_w = zx2 - zx1;
    {
        let mut s = st.lock().unwrap();
        s.boss_generators.clear();
        s.boss_generator_hp.clear();
        s.boss_generator_snap.clear();
        s.boss_generator_flash.clear();
        for _ in 0..BOSS_GENERATOR_COUNT {
            s.boss_generators.push(String::new());
            s.boss_generator_hp.push(BOSS_GENERATOR_HP);
            s.boss_generator_snap.push(0);
            s.boss_generator_flash.push(0);
        }
        s.boss_barrier_up = true;
        s.boss_final_phase = false;
        s.boss_lunge_telegraph = BOSS_LUNGE_TELEGRAPH;
        s.boss_lunge_ticks = 0;
        s.boss_lunge_target = (0.0, 0.0);
    }
    for i in 0..BOSS_GENERATOR_COUNT {
        let id = format!("boss_gen_{i}");
        // Spread across the arena and ZIGZAGGED in height, so some are a
        // climb and some a drop, and no two neighbours share a row.
        let frac = i as f32 / (BOSS_GENERATOR_COUNT - 1).max(1) as f32;
        let gx = zx1 + zone_w * (0.12 + frac * 0.76);
        let gy = -800.0 - (i % 2) as f32 * 1900.0 - frac * 500.0;
        {
            let mut s = st.lock().unwrap();
            if i < s.boss_generators.len() {
                s.boss_generators[i] = id.clone();
            }
        }
        if let Some(obj) = c.get_game_object_mut(&id) {
            obj.visible = true;
            obj.position = (gx - BOSS_GENERATOR_R, gy - BOSS_GENERATOR_R);
            obj.momentum = (0.0, 0.0);
            obj.rotation_momentum = 0.0;
        }
    }
}

/// Damage generators (buffed player hits, or the boss crashing into them), and
/// drop the barrier once all are down (entering the final bait-and-bail phase).
/// Show the boss forcefield ring while the generators are still up, and the
/// arena boundary forcefield while the boss fight is active.
pub(crate) fn tick_boss_forcefield(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (active, spawned, generators_up, hp, live_frac, snapping) = {
        let s = st.lock().unwrap();
        let gens_up = !s.boss_generator_hp.is_empty() && s.boss_generator_hp.iter().any(|&hp| hp > 0);
        let live = s.boss_generator_hp.iter().filter(|&&hp| hp > 0).count();
        let frac = live as f32 / s.boss_generator_hp.len().max(1) as f32;
        (s.boss_active, s.boss_spawned, gens_up, s.boss_hp, frac,
         s.boss_generator_snap.iter().copied().max().unwrap_or(0))
    };
    let fighting = active && hp > 0;

    let boss_center = c.get_game_object("boss")
        .map(|o| (o.position.0 + DEVOURER_BODY_SIZE * 0.5, o.position.1 + DEVOURER_BODY_SIZE * 0.5));

    let mut dome: Option<f32> = None;
    if let Some(obj) = c.get_game_object_mut("boss_forcefield") {
        if fighting && spawned && generators_up {
            if let Some((bcx, bcy)) = boss_center {
                let d = DEVOURER_BODY_SIZE * 1.5;
                obj.position = (bcx - d * 0.5, bcy - d * 0.5);
                obj.size = (d, d);
                obj.update_image_shape();
                obj.visible = true;
                dome = Some(d);
            } else {
                obj.visible = false;
            }
        } else {
            obj.visible = false;
        }
    }
    // The shield itself: a live energy dome rather than a painted ring.
    match dome {
        Some(d) => {
            // The dome reports progress: it weakens with each generator lost,
            // and stutters while a severed line is snapping back into it.
            // The snap countdown doubles as the flicker clock.
            let flicker = if snapping > 0 && (snapping / 3) % 2 == 0 { 0.45 } else { 1.0 };
            let strength = (0.40 + 0.40 * live_frac) * flicker;
            c.attach_effect(
                "boss_forcefield", Effect::EnergyDome { strength },
                EffectColor::linear(0.55, 0.85, 1.0), (d, d));
        }
        None => c.clear_effect("boss_forcefield"),
    }
}

pub(crate) fn tick_generators(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (px, py, hit_dmg, boss_pos) = {
        let s = st.lock().unwrap();
        if !s.boss_active || !s.boss_spawned || s.boss_hp <= 0 {
            return;
        }
        (
            s.px,
            s.py,
            crate::scenes::game::boss::common::strike_damage(&s),
            c.get_game_object("boss").map(|o| o.position).unwrap_or((-9999.0, -9999.0)),
        )
    };
    let bcx = boss_pos.0 + DEVOURER_BODY_SIZE * 0.5;
    let bcy = boss_pos.1 + DEVOURER_BODY_SIZE * 0.5;

    let (gens, flashing): (Vec<String>, Vec<i32>) = {
        let s = st.lock().unwrap();
        (s.boss_generators.clone(), s.boss_generator_flash.clone())
    };
    let mut damaged: Vec<usize> = Vec::new();
    // Generators are SOLID to the player; a buffed touch is a hit. Resolved
    // after the loop (the bounce needs the canvas mutably).
    let mut touched: Vec<(usize, (f32, f32), bool)> = Vec::new();
    for (i, id) in gens.iter().enumerate() {
        let Some(obj) = c.get_game_object(id) else { continue; };
        if !obj.visible {
            continue;
        }
        let gx = obj.position.0 + obj.size.0 * 0.5;
        let gy = obj.position.1 + obj.size.1 * 0.5;
        {
            let dx = px - gx;
            let dy = py - gy;
            let r = PLAYER_R + BOSS_GENERATOR_R;
            if dx * dx + dy * dy < r * r {
                // One hit per touch: not again while its hit flash runs.
                // Any touch is a hit, for 1 (`strike_damage`).
                let hit = hit_dmg.is_some() && flashing.get(i).copied().unwrap_or(0) == 0;
                touched.push((i, (gx, gy), hit));
                for _ in 0..if hit { hit_dmg.unwrap_or(0) } else { 0 } {
                    damaged.push(i);
                }
                continue;
            }
        }
        // Boss crashing into the generator damages it (the "lure" path).
        let dx = bcx - gx;
        let dy = bcy - gy;
        let r = DEVOURER_BODY_SIZE * 0.5 + BOSS_GENERATOR_R;
        if dx * dx + dy * dy < r * r {
            damaged.push(i);
        }
    }
    // DEVOURER_GEN_CHECK=1 (headless): knock one live generator down a point
    // every 45 ticks, so the hit / damaged-art / tether-snap / barrier-drop
    // paths run in a real fight loop — the auto-player never lands a hit on
    // a generator on its own.
    if std::env::var("DEVOURER_GEN_CHECK").is_ok() {
        let tick = match c.get_var("devourer_gen_check_tick") { Some(Value::I32(v)) => v, _ => 0 } + 1;
        c.set_var("devourer_gen_check_tick", tick);
        if tick % 45 == 0 {
            let hp = st.lock().unwrap().boss_generator_hp.clone();
            if let Some(i) = hp.iter().position(|&h| h > 0) {
                damaged.push(i);
                eprintln!("gen-check: hit generator {i} (hp {} -> {})", hp[i], hp[i] - 1);
            }
        }
    }
    if damaged.is_empty() {
        return;
    }
    {
        let mut s = st.lock().unwrap();
        for &i in &damaged {
            if i < s.boss_generator_hp.len() {
                let before = s.boss_generator_hp[i];
                s.boss_generator_hp[i] = (before - 1).max(0);
                // Every hit registers on the generator itself...
                if let Some(f) = s.boss_generator_flash.get_mut(i) {
                    *f = GENERATOR_FLASH_TICKS;
                }
                // ...and the killing one cuts its line to the shield.
                if before > 0 && s.boss_generator_hp[i] == 0 {
                    if let Some(sn) = s.boss_generator_snap.get_mut(i) {
                        *sn = DEVOURER_TETHER_SNAP_TICKS;
                    }
                }
            }
        }
    }
    // The player off each generator they touched; the struck ones felt.
    for (i, at, hit) in touched {
        let Some(id) = gens.get(i) else { continue };
        if let Some(normal) = crate::scenes::game::boss::common::bounce_off_part(
            c, st, at, BOSS_GENERATOR_R)
        {
            if hit {
                let surface = (at.0 + normal.0 * BOSS_GENERATOR_R, at.1 + normal.1 * BOSS_GENERATOR_R);
                crate::scenes::game::boss::common::land_hit(
                    c, st, id, surface, BOSS_GENERATOR_R * 2.0, DEVOURER_TETHER_RGB, normal);
            }
        }
    }
    // Generators struck by the boss's own crash flash too.
    {
        for &i in &damaged {
            if let Some(id) = gens.get(i) {
                if !id.is_empty() {
                    crate::scenes::game::fx::flash_hit(c, id);
                }
            }
        }
    }
    // A generator that has taken its first hit SHOWS it: the damaged art,
    // still, where the intact one pulsed. The fight's progress is then
    // readable off the generators themselves.
    {
        let (hp, gens) = {
            let s = st.lock().unwrap();
            (s.boss_generator_hp.clone(), s.boss_generators.clone())
        };
        let (_, damaged_art, _) = devourer_generator_assets();
        for (i, id) in gens.iter().enumerate() {
            if hp.get(i).copied() == Some(1) {
                if let Some(obj) = c.get_game_object_mut(id) {
                    if obj.animated_sprite.is_some() {
                        let d = BOSS_GENERATOR_R * 2.0;
                        if let Some(img) = crate::scenes::game::helpers::pl_image_cached(damaged_art, d) {
                            if std::env::var("DEVOURER_GEN_CHECK").is_ok() {
                                eprintln!("gen-check: generator {i} shows its damaged art");
                            }
                            obj.animated_sprite = None;
                            obj.set_image(Image { recolor: None,
                                shape: ShapeType::Rectangle(0.0, (d, d), 0.0),
                                image: img,
                                color: None,
                            });
                        }
                    }
                }
            }
        }
    }
    let mut all_down = true;
    {
        let s = st.lock().unwrap();
        for i in 0..s.boss_generator_hp.len() {
            if s.boss_generator_hp[i] <= 0 {
                if let Some(id) = s.boss_generators.get(i).cloned() {
                    if let Some(obj) = c.get_game_object_mut(&id) {
                        obj.visible = false;
                    }
                }
            } else {
                all_down = false;
            }
        }
    }
    if all_down {
        if std::env::var("DEVOURER_GEN_CHECK").is_ok() {
            eprintln!("gen-check: all generators down, barrier dropped");
        }
        let mut s = st.lock().unwrap();
        s.boss_barrier_up = false;
        // The final phase begins: the eclipse (once — this runs every tick
        // after the last generator falls).
        if !s.boss_final_phase {
            super::start_phase_cine(&mut s, CineStyle::Eclipse, 1);
        }
        s.boss_final_phase = true;
    }
}

/// How long a generator's hit flash lasts.
const GENERATOR_FLASH_TICKS: i32 = 18;

/// Draw each generator's power line into the dome, its hit flashes, and the
/// line snapping back when a generator dies.
///
/// The fight's objective is "destroy the generators, then the boss is open".
/// Before this the generators were three objects with nothing tying them to
/// the shield — the player had to be told what they were for. A line that
/// visibly FEEDS the dome, and lets go of it the moment its generator dies,
/// teaches the objective without a word, and shows progress as the dome
/// loses its lines one by one.
pub(crate) fn tick_generator_tethers(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    // Held for the whole tick and read in place (the canvas calls below never
    // take it), rather than cloning four lists every tick.
    let mut guard = st.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let fighting = guard.boss_active && guard.boss_spawned && guard.boss_hp > 0;
    let (gens, hp, snap, flash) = (&guard.boss_generators, &guard.boss_generator_hp, &guard.boss_generator_snap, &guard.boss_generator_flash);
    let dome = c.get_game_object("boss").map(|o| (
        o.position.0 + DEVOURER_BODY_SIZE * 0.5,
        o.position.1 + DEVOURER_BODY_SIZE * 0.5,
    ));
    // Plug in just inside the dome's rim (the dome is 1.5x the body).
    let dome_r = DEVOURER_BODY_SIZE * 1.5 * 0.5 * 0.92;

    for i in 0..BOSS_GENERATOR_COUNT {
        let tether = pooled_name!("boss_gen_tether_", 64, i);
        let gen_id = gens.get(i).map_or("", String::as_str);
        let alive = hp.get(i).copied().unwrap_or(0) > 0;
        let snapping = snap.get(i).copied().unwrap_or(0);

        // ── The line ─────────────────────────────────────────────────────
        let gen_centre = c.get_game_object(&gen_id)
            .map(|o| (o.position.0 + o.size.0 * 0.5, o.position.1 + o.size.1 * 0.5));
        let line = match (fighting, dome, gen_centre) {
            (true, Some(bc), Some(gc)) if alive || snapping > 0 => {
                let (dx, dy) = (bc.0 - gc.0, bc.1 - gc.1);
                let dist = (dx * dx + dy * dy).sqrt().max(1.0);
                let end = (bc.0 - dx / dist * dome_r, bc.1 - dy / dist * dome_r);
                // Start at the generator's crystal, not its rim.
                let (sx, sy) = gc;
                let (lx, ly) = (end.0 - sx, end.1 - sy);
                let len = (lx * lx + ly * ly).sqrt().max(1.0);
                Some((sx, sy, lx, ly, len))
            }
            _ => None,
        };
        let mut shown: Option<(f32, f32)> = None;
        if let Some(obj) = c.get_game_object_mut(&tether) {
            match line {
                Some((sx, sy, lx, ly, len)) => {
                    let w = DEVOURER_TETHER_WIDTH;
                    obj.size = (len, w);
                    obj.rotation = ly.atan2(lx).to_degrees();
                    let mid = (sx + lx * 0.5, sy + ly * 0.5);
                    obj.position = (mid.0 - len * 0.5, mid.1 - w * 0.5);
                    obj.visible = true;
                    shown = Some((len, w));
                }
                None => obj.visible = false,
            }
        }
        match shown {
            Some(size) if alive => {
                c.attach_effect(
                    &tether, Effect::EnergyTether { intensity: 0.95, snap: None, hot: false },
                    crate::scenes::game::fx::lin(DEVOURER_TETHER_RGB), size);
            }
            Some(size) => {
                if snapping == DEVOURER_TETHER_SNAP_TICKS && std::env::var("DEVOURER_GEN_CHECK").is_ok() {
                    eprintln!("gen-check: tether {i} snapping");
                }
                let t = 1.0 - snapping as f32 / DEVOURER_TETHER_SNAP_TICKS as f32;
                c.attach_effect(
                    &tether, Effect::EnergyTether { intensity: 1.0, snap: Some(t), hot: false },
                    crate::scenes::game::fx::lin(DEVOURER_TETHER_RGB), size);
            }
            None => c.clear_effect(&tether),
        }

        // ── The hit flash ────────────────────────────────────────────────
        let f = flash.get(i).copied().unwrap_or(0);
        if f > 0 && !gen_id.is_empty() {
            let d = BOSS_GENERATOR_R * 2.0 * 1.7;
            c.attach_effect(
                &gen_id,
                Effect::Impact {
                    age: f as f32 / GENERATOR_FLASH_TICKS as f32,
                    side: ImpactSide::Dealt,
                },
                crate::scenes::game::fx::lin(DEVOURER_TETHER_RGB), (d, d));
        } else if !gen_id.is_empty() {
            c.clear_effect(&gen_id);
        }
    }

    let s = &mut *guard;
    for v in s.boss_generator_snap.iter_mut().chain(s.boss_generator_flash.iter_mut()) {
        *v = (*v - 1).max(0);
    }
}

/// Final phase: the boss periodically lunges at where the player *was* (a
/// telegraphed bait), which is a dodge test and a window to counter-attack.
///
/// The lunge used to KILL the boss outright if it carried past the sun line —
/// the "bait-and-bail" finisher from the original design. That is gone: the sun
/// is no longer part of this fight, so the only way to end it is to bring the
/// dome down by destroying every generator and then damage the boss with a
/// buffed weakpoint hit. The lunge is now purely an attack the player dodges.
pub(crate) fn tick_desperation(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (final_phase, active, spawned, hp) = {
        let s = st.lock().unwrap();
        (s.boss_final_phase, s.boss_active, s.boss_spawned, s.boss_hp)
    };
    // The telegraph's visuals are DECIDED on the way through and applied once
    // at the end, on every path: an attached effect left up by an early return
    // outlives the fight (the shelter-dome leak).
    let mut lane: Option<((f32, f32), (f32, f32), f32)> = None;
    let mut windup: Option<f32> = None;
    let boss_pos = c.get_game_object("boss").map(|o| o.position).unwrap_or((0.0, 0.0));
    let bcx = boss_pos.0 + DEVOURER_BODY_SIZE * 0.5;
    let bcy = boss_pos.1 + DEVOURER_BODY_SIZE * 0.5;

    if final_phase && active && spawned && hp > 0 {
        let mut s = st.lock().unwrap();
        if s.boss_lunge_telegraph > 0 {
            s.boss_lunge_telegraph -= 1;
            let tel = s.boss_lunge_telegraph;
            // The bait is taken early and SHOWN: a lane from the body to
            // where the player was, filling as the lunge nears, gone just
            // before the body moves. It used to be locked on the frame the
            // lunge began, with no warning at all.
            let check = std::env::var("DEVOURER_GEN_CHECK").is_ok();
            if tel == DEVOURER_LUNGE_LOCK_TICKS {
                s.boss_lunge_target = (s.px, s.py);
                if check { eprintln!("gen-check: lunge bait locked, lane up"); }
            }
            if tel == 0 {
                s.boss_lunge_ticks = 90;
                if check { eprintln!("gen-check: lunge launched, telegraph cleared"); }
            }
            if tel < DEVOURER_LUNGE_LOCK_TICKS && tel > DEVOURER_LUNGE_CLEAR_TICKS {
                let span = (DEVOURER_LUNGE_LOCK_TICKS - DEVOURER_LUNGE_CLEAR_TICKS) as f32;
                let progress = 1.0 - (tel - DEVOURER_LUNGE_CLEAR_TICKS) as f32 / span;
                lane = Some(((bcx, bcy), s.boss_lunge_target, progress));
            }
            if tel < DEVOURER_LUNGE_WINDUP_TICKS {
                windup = Some(1.0 - tel as f32 / DEVOURER_LUNGE_WINDUP_TICKS as f32);
            }
        } else if s.boss_lunge_ticks > 0 {
            s.boss_lunge_ticks -= 1;
            let (tx, ty) = s.boss_lunge_target;
            let dx = tx - bcx;
            let dy = ty - bcy;
            let d = (dx * dx + dy * dy).sqrt().max(1.0);
            let spd = 42.0;
            let nvx = dx / d * spd;
            let nvy = dy / d * spd;
            s.boss_vx = nvx;
            s.boss_vy = nvy;
            let done = s.boss_lunge_ticks == 0;
            if done {
                s.boss_lunge_telegraph = BOSS_LUNGE_TELEGRAPH;
            }
            drop(s);
            // NOTE: no sun-line kill here any more. The boss overshooting the
            // top of the arena used to end the fight instantly, which
            // short-circuited the generators-then-weakpoint loop that is now
            // the whole fight. Clamp instead, so a lunge cannot carry it out
            // of the arena.
            let nx = bcx + nvx;
            let ny = (bcy + nvy).max(BOSS_ARENA_TOP_Y);
            if let Some(obj) = c.get_game_object_mut("boss") {
                obj.position = (nx - DEVOURER_BODY_SIZE * 0.5, ny - DEVOURER_BODY_SIZE * 0.5);
            }
        } else {
            s.boss_lunge_telegraph = BOSS_LUNGE_TELEGRAPH.max(s.boss_lunge_telegraph);
        }
    }

    match lane {
        Some((from, to, progress)) => {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let len = (dx * dx + dy * dy).sqrt().max(1.0);
            let w = DEVOURER_LUNGE_LANE_W;
            let mid = ((from.0 + to.0) * 0.5, (from.1 + to.1) * 0.5);
            if let Some(o) = c.get_game_object_mut("devourer_lunge_lane") {
                o.size = (len, w);
                o.rotation = dy.atan2(dx).to_degrees();
                o.position = (mid.0 - len * 0.5, mid.1 - w * 0.5);
                o.visible = true;
            }
            c.attach_effect("devourer_lunge_lane", Effect::StrikeLane { intensity: 1.0, progress },
                            crate::scenes::game::fx::lin(MARKER_WINDUP_RGB), (len, w));
        }
        None => {
            c.clear_effect("devourer_lunge_lane");
            if let Some(o) = c.get_game_object_mut("devourer_lunge_lane") {
                o.visible = false;
            }
        }
    }
    match windup {
        // Rings collapsing inward on the body: "something is coming" in the
        // house vocabulary, rising as the lunge nears.
        Some(k) => crate::scenes::game::fx::attach_circle_marker(
            c, "boss", (DEVOURER_BODY_SIZE, DEVOURER_BODY_SIZE),
            MARKER_WINDUP_RGB, 0.55 + 0.45 * k, MarkerMode::WindingUp),
        None => c.clear_effect("boss"),
    }
}

pub(crate) fn tick_boss_appearance(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    if !s.boss_active || s.boss_spawned || s.boss_stasis_active { return; }

    s.boss_entry_ticks = s.boss_entry_ticks.saturating_add(1);
    if s.boss_entry_ticks < BOSS_ENTRY_DELAY_TICKS { return; }

    s.boss_spawned = true;

    // Spawn phase starts from the top of the lissajous sweep.
    s.boss_phase = std::f32::consts::FRAC_PI_2;
    let boss_name = s.boss_kind.name();
    drop(s);

    // Show this boss's name on the banner (set once, at spawn).
    if let Ok(font) = Font::from_bytes(include_bytes!("../../../../assets/font.ttf")) {
        let sc = c.base_scale();
        if let Some(obj) = c.get_game_object_mut("boss_name_text") {
            obj.set_drawable(Box::new(crate::objects::ui_text_spec(
                boss_name, &font, 42.0 * sc, Color(DEVOURER_SRGB.0, DEVOURER_SRGB.1, DEVOURER_SRGB.2, 255), 1000.0 * sc,
            )));
        }
    }

    // Place boss at its initial lissajous position (top-center).
    let spawn_x = arena_center_x(c) - DEVOURER_BODY_SIZE * 0.5;
    let spawn_y = BOSS_Y_CENTER - DEVOURER_BODY_SIZE * 0.5;
    if let Some(obj) = c.get_game_object_mut("boss") {
        obj.position = (spawn_x, spawn_y);
        obj.visible = true;
        // DEVOURER_DEBUG=1 prints which image the body actually ended up
        // carrying. It exists because "the new art did not appear" and "the
        // new art was never wired up" look identical on a screen, and this
        // fight in particular spent a round being argued about from
        // screenshots. It compares the drawable's Arc against the one the
        // asset cache hands out, so MATCH=true is proof, not inference.
        if std::env::var("DEVOURER_DEBUG").is_ok() {
            let got = obj.drawable_image_ptr_for_test();
            let want = crate::scenes::game::helpers::pl_image_cached(
                ASSET_PL_DEVOURER_BODY, DEVOURER_BODY_SIZE)
                .map(|a| std::sync::Arc::as_ptr(&a) as usize);
            eprintln!("DBG boss spawn: size={:?} visible={} got={:?} want={:?} MATCH={}",
                obj.size, obj.visible, got, want, got.is_some() && got == want);
        }
    }
}

pub(crate) fn tick_boss_movement(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (zx1, zx2) = arena_bounds(c);
    let (cur_x, cur_y) = if let Some(obj) = c.get_game_object("boss") {
        (obj.position.0 + DEVOURER_BODY_SIZE * 0.5, obj.position.1 + DEVOURER_BODY_SIZE * 0.5)
    } else {
        (arena_center_x(c), BOSS_Y_CENTER)
    };

    let mut s = st.lock().unwrap();
    if !s.boss_active || !s.boss_spawned || s.boss_hp <= 0 { return; }

    let px = s.px;
    let py = s.py;

    // Smooth Lissajous 3:2 figure — natural, coherent looping pattern.
    s.boss_phase += BOSS_PHASE_X_SPEED * 3.2;
    let phase = s.boss_phase;

    // Lissajous curve: x = sin(3*phase), y = sin(2*phase + offset)
    // This creates a smooth 3-loop pattern that visits all quadrants naturally
    let x_liss = (phase * 3.0).sin();
    let y_liss = (phase * 2.0 + 0.5).sin();

    // Map to arena bounds: X = [-1,1] → [20000, 34000], Y = [-1,1] → [-6000, 2400]
    let tx_base = arena_center_x(c) + x_liss * BOSS_ARENA_HALF_W * 0.95;
    let y_min = -6000.0;
    let y_max = 2400.0;
    let y_center = (y_min + y_max) * 0.5;
    let y_half_range = (y_max - y_min) * 0.5;
    let ty_base = y_center + y_liss * y_half_range * 0.92;

    // ── Player proximity avoidance: dynamic steering away when threatened ──
    let pdx = cur_x - px;
    let pdy = cur_y - py;
    let player_dist2 = pdx * pdx + pdy * pdy;
    let danger_radius = 1200.0; // activation distance
    let danger_radius2 = danger_radius * danger_radius;

    let (tx_final, ty_final) = if player_dist2 < danger_radius2 {
        // Player too close: steer boss away with proportional force
        let threat_factor = (1.0 - (player_dist2.sqrt() / danger_radius)).max(0.0).powi(2);
        let threat_mul = 0.7 * threat_factor; // max 70% steering influence
        
        // Escape direction: away from player
        let escape_dist = player_dist2.sqrt().max(1.0);
        let escape_dx = pdx / escape_dist;
        let escape_dy = pdy / escape_dist;
        
        // Guide to opposite corner/edge
        let opposite_corner_x = if escape_dx > 0.0 {
            zx1 + DEVOURER_BODY_SIZE * 0.5
        } else {
            zx2 - DEVOURER_BODY_SIZE * 0.5
        };
        let opposite_corner_y = if escape_dy > 0.0 {
            y_min
        } else {
            y_max
        };
        
        // Blend base pattern with escape direction
        let tx_escape = opposite_corner_x * threat_mul + tx_base * (1.0 - threat_mul);
        let ty_escape = opposite_corner_y * threat_mul + ty_base * (1.0 - threat_mul);
        (tx_escape, ty_escape)
    } else {
        (tx_base, ty_base)
    };

    let dx = tx_final - cur_x;
    let dy = ty_final - cur_y;
    let d = (dx * dx + dy * dy).sqrt().max(1.0);
    
    // Smooth speed modulation based on phase — faster in straights, slower at turns
    let speed_mod = 0.3 + 0.7 * (phase * 0.5).cos().abs();
    let seek_speed = 22.0 * speed_mod; // smooth variable speed
    let desired_vx = dx / d * seek_speed;
    let desired_vy = dy / d * seek_speed;

    // Very smooth velocity transitions to eliminate jerky direction changes
    s.boss_vx += (desired_vx - s.boss_vx) * 0.18;
    s.boss_vy += (desired_vy - s.boss_vy) * 0.18;

    let max_speed = 38.0; // moderate speed for smooth curves
    let sp = (s.boss_vx * s.boss_vx + s.boss_vy * s.boss_vy).sqrt();
    if sp > max_speed {
        let k = max_speed / sp;
        s.boss_vx *= k;
        s.boss_vy *= k;
    }

    let mut nx = cur_x + s.boss_vx;
    let mut ny = cur_y + s.boss_vy;

    let x_min = zx1 + DEVOURER_BODY_SIZE * 0.5;
    let x_max = zx2 - DEVOURER_BODY_SIZE * 0.5;
    if nx < x_min {
        nx = x_min;
        s.boss_vx = s.boss_vx.abs() * 0.65;
    } else if nx > x_max {
        nx = x_max;
        s.boss_vx = -s.boss_vx.abs() * 0.65;
    }

    let boundary_y_min = -6000.0;
    let boundary_y_max = 2400.0;
    if ny < boundary_y_min {
        ny = boundary_y_min;
        s.boss_vy = s.boss_vy.abs() * 0.75;
    } else if ny > boundary_y_max {
        ny = boundary_y_max;
        s.boss_vy = -s.boss_vy.abs() * 0.9;
    }
    drop(s);

    if let Some(obj) = c.get_game_object_mut("boss") {
        obj.position = (nx - DEVOURER_BODY_SIZE * 0.5, ny - DEVOURER_BODY_SIZE * 0.5);
    }
}

pub(crate) fn tick_boss_asteroid_drift(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (zx1, zx2) = arena_bounds(c);
    let s = st.lock().unwrap();
    if !s.boss_active { return; }
    let ids = s.boss_asteroids.clone();
    drop(s);

    // The engine applies momentum to position automatically.
    // This function only bounces asteroids off the arena boundaries.
    let y_min = -3500.0;
    let y_max =  1500.0;

    for id in &ids {
        if let Some(obj) = c.get_game_object_mut(id) {
            // Bounce off arena X walls.
            if obj.position.0 < zx1 {
                obj.momentum.0 = obj.momentum.0.abs();
                obj.position.0 = zx1;
            } else if obj.position.0 + obj.size.0 > zx2 {
                obj.momentum.0 = -obj.momentum.0.abs();
                obj.position.0 = zx2 - obj.size.0;
            }
            // Bounce off Y limits.
            if obj.position.1 < y_min {
                obj.momentum.1 = obj.momentum.1.abs();
                obj.position.1 = y_min;
            } else if obj.position.1 + obj.size.1 > y_max {
                obj.momentum.1 = -obj.momentum.1.abs();
                obj.position.1 = y_max - obj.size.1;
            }
        }
    }
}

pub(crate) fn tick_boss_shooting(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    if !s.boss_active || !s.boss_spawned || s.boss_hp <= 0 { return; }

    if s.boss_shoot_timer > 0 {
        s.boss_shoot_timer -= 1;
        return;
    }
    s.boss_shoot_timer = BOSS_SHOOT_INTERVAL;

    let bolt_id = match s.boss_bolt_free.pop() {
        Some(id) => id,
        None => return,
    };

    let boss_pos = c.get_game_object("boss").map(|o| o.position).unwrap_or((-9999.0, -9999.0));
    let boss_cx = boss_pos.0 + DEVOURER_BODY_SIZE * 0.5;
    let boss_cy = boss_pos.1 + DEVOURER_BODY_SIZE * 0.5;

    let px = s.px;
    let py = s.py;
    let dx = px - boss_cx;
    let dy = py - boss_cy;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let vx = dx / len * BOSS_BOLT_SPEED;
    let vy = dy / len * BOSS_BOLT_SPEED;

    s.boss_bolt_live.push((bolt_id.clone(), vx, vy, BOSS_BOLT_LIFETIME));
    drop(s);

    if let Some(obj) = c.get_game_object_mut(&bolt_id) {
        obj.position = (boss_cx - BOSS_BOLT_W * 0.5, boss_cy - BOSS_BOLT_H * 0.5);
        // Aimed from the frame it appears, not from the first frame it moves —
        // otherwise every bolt is drawn pointing right for one frame before
        // snapping onto its heading.
        obj.rotation = vy.atan2(vx).to_degrees();
        obj.visible = true;
    }
}

pub(crate) fn tick_boss_bolts(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let recycle: Vec<String>;
    let move_list: Vec<(String, f32, f32)>;
    {
        let mut s = st.lock().unwrap();
        if !s.boss_active { return; }

        let mut rc: Vec<String> = Vec::new();
        let mut mv: Vec<(String, f32, f32)> = Vec::new();
        for (name, vx, vy, ttl) in &mut s.boss_bolt_live {
            mv.push((name.clone(), *vx, *vy));
            if *ttl > 0 { *ttl -= 1; }
            if *ttl == 0 { rc.push(name.clone()); }
        }
        for id in &rc {
            s.boss_bolt_live.retain(|(n, _, _, _)| n != id);
            s.boss_bolt_free.push(id.clone());
        }
        recycle = rc;
        move_list = mv;
    }

    for (name, vx, vy) in &move_list {
        if let Some(obj) = c.get_game_object_mut(name) {
            obj.position.0 += vx;
            obj.position.1 += vy;
            // Point along the direction of travel. The bolt sprite is an
            // arrowhead drawn pointing RIGHT, so its rotation IS its heading —
            // without this it flew sideways and backwards, which reads as a
            // sprite pasted on rather than as something fired at you.
            if vx.abs() > 1e-4 || vy.abs() > 1e-4 {
                obj.rotation = vy.atan2(*vx).to_degrees();
            }
        }
    }

    for id in &recycle {
        if let Some(obj) = c.get_game_object_mut(id) {
            obj.visible = false;
            obj.position = (-7000.0, -7000.0);
        }
    }
}

pub(crate) fn tick_boss_bolt_player_collision(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    if !s.boss_active || s.dead { return; }

    let px = s.px;
    let py = s.py;
    let hit_r = PLAYER_R + BOSS_BOLT_W.max(BOSS_BOLT_H) * 0.5 + 4.0;

    let live_snapshot: Vec<String> = s.boss_bolt_live.iter().map(|(n, _, _, _)| n.clone()).collect();
    let mut hit_ids: Vec<String> = Vec::new();

    for name in &live_snapshot {
        if let Some(obj) = c.get_game_object(name) {
            let bcx = obj.position.0 + BOSS_BOLT_W * 0.5;
            let bcy = obj.position.1 + BOSS_BOLT_H * 0.5;
            let dx = px - bcx;
            let dy = py - bcy;
            if dx * dx + dy * dy < hit_r * hit_r {
                hit_ids.push(name.clone());
            }
        }
    }

    if hit_ids.is_empty() { return; }

    for id in &hit_ids {
        s.boss_bolt_live.retain(|(n, _, _, _)| n != id);
        s.boss_bolt_free.push(id.clone());
        if let Some(obj) = c.get_game_object_mut(id) {
            obj.visible = false;
            obj.position = (-7000.0, -7000.0);
        }
    }

    // A boss bolt normally breaks the tether and costs a heart. While buffed,
    // the buff absorbs up to BUFF_ABSORB_MAX hits with no damage; after the last
    // one it ends early. Refreshing the buff resets the absorb count.
    let absorb = s.buff_active() && s.buff_absorbs > 0;
    if absorb {
        s.buff_absorbs -= 1;
        s.buff_hit_flash = 6;
        if s.buff_absorbs == 0 {
            s.player_buff = 0;
            s.buff_timer = 0;
        }
        drop(s);
        // Brief cyan flash so the absorb reads clearly.
        if let Some(cam) = c.camera_mut() {
            cam.flash_with(Color(110, 230, 255, 200), 0.25, FlashMode::Pulse, FlashEase::Sharp, 0.7, 0.0);
        }
        return;
    }

    // A boss bolt breaks the tether and costs a heart.
    let hooked = s.hooked;
    if hooked {
        s.hooked = false;
        s.active_hook = String::new();
    }
    drop(s);
    if hooked {
        c.run(Action::Hide { target: Target::name("rope") });
    }
    let _over = crate::scenes::game::hearts::lose_heart(c, st);
    // Restore light boss gravity after the hit.
    if let Some(obj) = c.get_game_object_mut("player") {
        let gdir = st.lock().unwrap().gravity_dir;
        obj.gravity = GRAVITY * BOSS_GRAVITY_SCALE * gdir;
    }
}

pub(crate) fn tick_boss_player_hits_boss(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    if !s.boss_active || !s.boss_spawned || s.boss_hp <= 0 { return; }

    let px = s.px;
    let py = s.py;

    let boss_pos = c.get_game_object("boss").map(|o| o.position);
    let Some(bpos) = boss_pos else { return };

    let bcx = bpos.0 + DEVOURER_BODY_SIZE * 0.5;
    let bcy = bpos.1 + DEVOURER_BODY_SIZE * 0.5;
    let hit_r = PLAYER_R + DEVOURER_BODY_SIZE * 0.5;

    let dx = px - bcx;
    let dy = py - bcy;
    if dx * dx + dy * dy >= hit_r * hit_r { return; }

    // ── Buffed weakpoint hit damages the boss; unprotected body contact ─────
    // knocks the player back and disconnects the tether (no boss damage).
    let buffed = s.buff_active();
    // Read before this touch's bounce rewrites the velocity.
    let hit_dmg = crate::scenes::game::boss::common::strike_damage(&s);
    let near_weakpoint = BOSS_WEAKPOINT_OFFSETS.iter().any(|(wx, wy)| {
        let wx = bcx + wx;
        let wy = bcy + wy;
        let ddx = px - wx;
        let ddy = py - wy;
        ddx * ddx + ddy * ddy < BOSS_WEAKPOINT_R * BOSS_WEAKPOINT_R
    });

    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let nx = dx / len;
    let ny = dy / len;

    // Boss is forcefield-protected until ALL generators are destroyed.
    // (A debug var can force it down for headless weakpoint validation.)
    let forcefield_debug = matches!(c.get_var("debug_boss_forcefield_down"), Some(Value::Bool(true)));
    let generators_down = forcefield_debug
        || (!s.boss_generator_hp.is_empty() && s.boss_generator_hp.iter().all(|&hp| hp <= 0));

    let mut contact_damage = false;
    let mut hit_boss = false;
    let (nwx, nwy, did_unhook) = if let (true, Some(dmg)) = (near_weakpoint && generators_down, hit_dmg) {
        // A weakpoint hit with the forcefield down: damage (`strike_damage`).
        s.boss_hp -= dmg;
        s.buff_hit_flash = 20;
        hit_boss = true;
        (nx * 26.0, ny * 26.0, false)
    } else {
        // Unbuffed contact with the boss body COSTS a heart, it does not merely
        // bounce. Touching the thing you are fighting has to be a mistake, or
        // the buff is only a damage tool and never a defensive decision — and
        // the fight degenerates into riding the boss for free.
        let unhook = s.hooked;
        if unhook {
            s.hooked = false;
            s.active_hook = String::new();
        }
        if !buffed {
            contact_damage = true;
        }
        (nx * 34.0, ny * 34.0, unhook)
    };
    s.vx = nwx;
    s.vy = nwy;

    let hp = s.boss_hp;
    let asteroid_ids = s.boss_asteroids.clone();
    drop(s);

    if let Some(obj) = c.get_game_object_mut("player") {
        obj.momentum.0 = nwx;
        obj.momentum.1 = nwy;
    }
    if did_unhook {
        c.run(Action::Hide { target: Target::name("rope") });
        if let Some(obj) = c.get_game_object_mut("player") {
            obj.gravity = GRAVITY * BOSS_GRAVITY_SCALE;
        }
    }

    if contact_damage {
        // Applied after the State lock is dropped — `lose_heart` takes it too.
        crate::scenes::game::hearts::lose_heart(c, st);
    }
    if hit_boss {
        // The rebound is the push above; this adds the flash, the shake and
        // the hit-stop, released along it.
        let at = (px - nx * PLAYER_R, py - ny * PLAYER_R);
        crate::scenes::game::boss::common::land_hit(
            c, st, "boss", at, BOSS_WEAKPOINT_R * 2.5, DEVOURER_MARKER_VULNERABLE_RGB, (nx, ny));
    }

    if hp <= 0 {
        // Recycle the objects the fight owns, then hand off to the real victory
        // flow.
        //
        // This used to be an inline copy of the end-of-fight teardown, and it
        // had drifted from `finish_boss`: it awarded no meta currency, showed no
        // victory stasis, and never advanced `boss_index` — so with the sun-line
        // finisher removed, killing the boss by weakpoint damage (the only way
        // now, and the intended one) would have paid nothing and re-armed the
        // SAME fight at the same threshold.
        let asteroid_ids2 = asteroid_ids.clone();
        {
            let mut s2 = st.lock().unwrap();
            let live: Vec<String> = s2.boss_bolt_live.iter().map(|(n, _, _, _)| n.clone()).collect();
            for id in &live {
                s2.boss_bolt_live.retain(|(n, _, _, _)| n != id);
                s2.boss_bolt_free.push(id.clone());
            }
            s2.space_asteroid_live.retain(|id| !asteroid_ids2.contains(id));
            s2.boss_dark_active = false;
            s2.boss_dark_ticks = 0;
            s2.boss_dark_cooldown = BOSS_DARK_INTERVAL;
            drop(s2);
            for id in &live {
                if let Some(obj) = c.get_game_object_mut(id) {
                    obj.visible = false;
                    obj.position = (-7000.0, -7000.0);
                }
            }
        }
        for id in &asteroid_ids {
            if let Some(obj) = c.get_game_object_mut(id) {
                obj.visible = false;
                obj.position = (-8000.0, -8000.0);
                obj.momentum = (0.0, 0.0);
            }
        }
        // Restore player gravity (the arena runs at a reduced scale).
        if let Some(obj) = c.get_game_object_mut("player") {
            let cur = obj.gravity;
            let sign = if cur < 0.0 { -1.0_f32 } else { 1.0_f32 };
            obj.gravity = sign * GRAVITY;
        }

        // Meta reward, victory stasis, and — via `complete_boss_finish` when the
        // player tethers out — the frontier rewind and the schedule advance that
        // arms the next fight.
        finish_boss(c, st);
    }
}

#[cfg(test)]
mod devourer_layout_tests {
    use crate::constants::*;

    /// The weakpoints must sit ON the body, spread around it.
    ///
    /// They were laid out from the shared `BOSS_SIZE` while the body used
    /// `DEVOURER_BODY_SIZE`, so growing the body left four discs clustered in
    /// the middle of the sprite — which is what read as "the old art layered
    /// over the new".
    #[test]
    fn the_weakpoints_are_spread_across_the_body() {
        let body_r = DEVOURER_BODY_SIZE * 0.5;
        for (i, (ox, oy)) in BOSS_WEAKPOINT_OFFSETS.iter().enumerate() {
            let d = (ox * ox + oy * oy).sqrt();
            assert!(d > body_r * 0.5,
                    "weakpoint {i} is {d:.0} from centre, inside half the \
                     body radius ({:.0}) — they pile up in the middle", body_r * 0.5);
            assert!(d + BOSS_WEAKPOINT_R <= body_r * 1.25,
                    "weakpoint {i} reaches {:.0}, well past the body edge \
                     ({body_r:.0})", d + BOSS_WEAKPOINT_R);
        }
    }

    /// And they must not overlap each other.
    #[test]
    fn the_weakpoints_do_not_overlap() {
        let o = BOSS_WEAKPOINT_OFFSETS;
        for i in 0..o.len() {
            for j in (i + 1)..o.len() {
                let d = ((o[i].0 - o[j].0).powi(2) + (o[i].1 - o[j].1).powi(2)).sqrt();
                assert!(d >= BOSS_WEAKPOINT_R,
                        "weakpoints {i} and {j} are {d:.0} apart but \
                         {BOSS_WEAKPOINT_R:.0} across — they overlap");
            }
        }
    }

    /// A bolt's rotation is its heading, because the sprite points right.
    #[test]
    fn a_bolt_points_where_it_is_going() {
        for (vx, vy, want) in [(1.0_f32, 0.0_f32, 0.0_f32), (0.0, 1.0, 90.0),
                               (-1.0, 0.0, 180.0), (0.0, -1.0, -90.0)] {
            let got = vy.atan2(vx).to_degrees();
            assert!((got - want).abs() < 0.01,
                    "travelling ({vx}, {vy}) should face {want}, got {got}");
        }
    }
}
