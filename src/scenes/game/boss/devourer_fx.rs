//! devourer_fx.rs — the Sun Devourer's attacks, a black sun.
//!
//! The Devourer has eaten the light (its whole fight is dark), so its look is
//! an eclipse: black at the heart, a burning red-gold rim, smoke and embers.
//!
//! * its body wears a corona — flame tongues standing off its rim all the
//!   time, so it reads as a sun gone dark rather than a sprite in the dark;
//! * its bolts are black fire: a red-gold halo round each, dragging smoke and
//!   embers behind it;
//! * its lunge leaves a wake of dark corona and a ring where it sets off;
//! * the generators' tethers crackle with dark-gold lightning.
//!
//! Visual only: it reads where the fight puts things and never changes them.

use quartz::*;
use std::sync::{Arc, Mutex, OnceLock};

use crate::constants::*;
use crate::state::*;
use super::fx_kit::{self as k, Bolts, P, Pool};
use super::gpu_fx::{Anchor, Spray, Trailed, Trails};

const EMBER: [u8; 3] = [255, 170, 60];
const RIM: [u8; 3] = [255, 80, 30];
const SMOKE_C: [u8; 3] = [70, 25, 40];

struct Fx {
    rng: u64,
    t: u32,
    corona: Pool,
    smoke: Pool,
    embers: Pool,
    bolts: Bolts,
    was_lunging: bool,
    made: bool,
    gpu: GpuCorona,
    bolt_trails: Trails,
}

/// The corona, its rim embers, the lunge's wake, sparks and ring as GPU emitters
/// (`LookOptions::gpu_bursts`); each particle stays where it was released, as in the pools.
/// The bolts' smoke and embers stay in the pools for now.
struct GpuCorona {
    flames: Anchor,
    embers: Anchor,
    wake: Anchor,
    ring: Anchor,
    is_playing: bool,
    is_lunging: bool,
}

impl GpuCorona {
    /// Release points round the rim; each sprays outward over its share of the circle.
    const POINTS: usize = 8;
    const FLAME_NAMES: [&'static str; Self::POINTS] =
        ["dfx_g_flame_0", "dfx_g_flame_1", "dfx_g_flame_2", "dfx_g_flame_3", "dfx_g_flame_4", "dfx_g_flame_5", "dfx_g_flame_6", "dfx_g_flame_7"];
    const EMBER_NAMES: [&'static str; Self::POINTS] =
        ["dfx_g_ember_0", "dfx_g_ember_1", "dfx_g_ember_2", "dfx_g_ember_3", "dfx_g_ember_4", "dfx_g_ember_5", "dfx_g_ember_6", "dfx_g_ember_7"];
    const SPARK_NAMES: [&'static str; Self::POINTS] =
        ["dfx_g_spark_0", "dfx_g_spark_1", "dfx_g_spark_2", "dfx_g_spark_3", "dfx_g_spark_4", "dfx_g_spark_5", "dfx_g_spark_6", "dfx_g_spark_7"];
    const WAKE: &'static str = "dfx_g_wake";
    const RING: &'static str = "dfx_g_ring";

    fn new() -> Self {
        Self {
            flames: Anchor::new("dfx_g_flames", 20),
            embers: Anchor::new("dfx_g_embers", 31),
            wake: Anchor::new("dfx_g_wake_at", 29),
            ring: Anchor::new("dfx_g_ring_at", 31),
            is_playing: false,
            is_lunging: false,
        }
    }

    /// Keep the emitters on the body at `at`, starting them on the first tick it shows; the
    /// wake and sparks run while `is_lunging`.
    fn follow(&mut self, c: &mut Canvas, at: (f32, f32), is_lunging: bool) {
        let reach = DEVOURER_BODY_SIZE * 2.4;
        for anchor in [&mut self.flames, &mut self.embers, &mut self.wake] { anchor.place(c, at, reach); }
        if !self.is_playing {
            self.is_playing = true;
            self.play_corona(c);
        }
        if is_lunging != self.is_lunging {
            self.is_lunging = is_lunging;
            if is_lunging { self.play_lunge(c); } else { Self::stop_all(c, &Self::SPARK_NAMES, Self::WAKE); }
        }
    }

    fn play_corona(&self, c: &mut Canvas) {
        let r = DEVOURER_BODY_SIZE * 0.5;
        let share = 1.0 / Self::POINTS as f32;
        // The pool held 90 flames of 26-42 ticks: about 2.65 released a tick, round the rim.
        let flame = Spray::with_image(Spray::flame_along()).stream(2.65 * share).life((26.0, 42.0))
            .within(r * 0.4).size(r * 0.45, 0.3, -0.3).stretch(51.0).tint([255, 225, 130], [230, 40, 20], 1.0, 0.15);
        let ember = Spray::new(k::DOT).stream(share / 3.0).life((50.0, 50.0)).within(r * 0.2)
            .drag(0.98, (0.0, 0.0)).size(30.0, 0.0, 0.0).tint(EMBER, RIM, 1.0, 0.08);
        let rim = Spray::round(r * 1.32, Self::POINTS).into_iter().zip(Spray::round(r, Self::POINTS));
        for (index, ((flame_at, out), (ember_at, _))) in rim.enumerate() {
            let seed = 0xDF00 + 2 * index as u32;
            flame.clone().launch((3.0, 3.0), out, 360.0 * share).seed(seed).play(c, Self::FLAME_NAMES[index], &self.flames, flame_at);
            ember.clone().launch((6.0, 6.0), out, 360.0 * share).seed(seed + 1).play(c, Self::EMBER_NAMES[index], &self.embers, ember_at);
        }
    }

    /// The lunge's wake of dark smoke over the body and sparks thrown off its rim.
    fn play_lunge(&self, c: &mut Canvas) {
        let r = DEVOURER_BODY_SIZE * 0.5;
        let share = 1.0 / Self::POINTS as f32;
        Spray::new(k::SMOKE).stream(2.5).life((36.0, 36.0)).within(r * 0.5).size(DEVOURER_BODY_SIZE * 0.65, 0.23, 0.8)
            .spin(1.0).tint(SMOKE_C, [20, 5, 15], 0.7, 0.08).seed(0xDF40).play(c, Self::WAKE, &self.wake, (0.0, 0.0));
        let spark = Spray::new(k::SPARK).stream(2.0 * share).life((30.0, 30.0)).within(r * 0.2).drag(0.95, (0.0, 0.0))
            .size(16.0, 0.0, 0.0).stretch(15.4).tint([255, 220, 140], RIM, 1.0, 0.08);
        for (index, (at, out)) in Spray::round(r, Self::POINTS).into_iter().enumerate() {
            spark.clone().launch((10.0, 10.0), out, 360.0 * share).seed(0xDF50 + index as u32).play(c, Self::SPARK_NAMES[index], &self.embers, at);
        }
    }

    fn stop_all(c: &mut Canvas, names: &[&str], also: &str) {
        for name in names.iter().chain(&[also]) { c.stop_particles(name); }
    }

    /// The body is gone: release nothing more, and let what is in flight live out.
    fn stop(&mut self, c: &mut Canvas) {
        if !self.is_playing { return; }
        self.is_playing = false;
        self.is_lunging = false;
        Self::stop_all(c, &Self::FLAME_NAMES, Self::WAKE);
        Self::stop_all(c, &Self::EMBER_NAMES, Self::RING);
        Self::stop_all(c, &Self::SPARK_NAMES, Self::WAKE);
    }

    /// The lunge sets off from `at`: a ring left there, growing.
    fn ring(&mut self, c: &mut Canvas, at: (f32, f32)) {
        let across = DEVOURER_BODY_SIZE * 1.2;
        self.ring.place(c, at, across * 3.5);
        Spray::new(k::RING).life((24.0, 24.0)).size(across, 0.0, 2.4).tint([255, 200, 120], RIM, 1.0, 0.01)
            .seed(0xDF80).play(c, Self::RING, &self.ring, (0.0, 0.0));
    }

    fn clear(&mut self, c: &mut Canvas) {
        self.is_playing = false;
        self.is_lunging = false;
        let names = Self::FLAME_NAMES.iter().chain(&Self::EMBER_NAMES).chain(&Self::SPARK_NAMES).chain(&[Self::WAKE, Self::RING]);
        for name in names { c.remove_particles(name); }
        for anchor in [&self.flames, &self.embers, &self.wake, &self.ring] { anchor.hide(c); }
    }
}

fn fx() -> &'static Mutex<Fx> {
    static F: OnceLock<Mutex<Fx>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(Fx {
        rng: 0xDE_70_0E2,
        t: 0,
        corona: Pool::new("dfx_corona", 90, 20),
        smoke: Pool::new("dfx_smoke", 90, 29),
        embers: Pool::new("dfx_ember", 100, 31),
        bolts: Bolts::new("dfx_bolt", 60, 19),
        was_lunging: false,
        made: false,
        gpu: GpuCorona::new(),
        bolt_trails: Fx::bolt_trails(),
    }))
}

/// Every boss frame (after the fight's own tick).
pub(crate) fn tick(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (on, frozen, lunging, alive) = {
        let s = st.lock().unwrap();
        (s.boss_active && s.boss_kind == BossKind::SunDevourer && s.boss_spawned,
         super::phase_cine_active(&s), s.boss_lunge_ticks > 0, s.boss_hp > 0)
    };
    let mut guard = fx().lock().unwrap();
    let f = &mut *guard;
    if !on {
        if f.made {
            f.made = false;
            f.corona.clear(c); f.smoke.clear(c); f.embers.clear(c); f.bolts.draw(c, &[]);
            f.gpu.clear(c);
            f.bolt_trails.clear(c);
            k::hide(c, "dfx_rim");
            for (_, glow) in Fx::bolt_names() { k::hide(c, glow); }
        }
        return;
    }
    if !f.made {
        f.made = true;
        k::ensure(c, "dfx_rim", 20);
        for (_, glow) in Fx::bolt_names() { k::ensure(c, glow, 30); }
    }
    if !frozen { f.t = f.t.wrapping_add(1); }
    let t = f.t as f32;
    let rng = &mut { f.rng };
    let tau = std::f32::consts::TAU;
    let on_gpu = Spray::is_on();

    // ── The body's corona ──
    let body = c.get_game_object("boss").filter(|o| o.visible)
        .map(|o| (o.position.0 + o.size.0 * 0.5, o.position.1 + o.size.1 * 0.5));
    if let (Some((x, y)), true) = (body, alive) {
        let r = DEVOURER_BODY_SIZE * 0.5;
        let s = DEVOURER_BODY_SIZE * (2.4 + 0.1 * (t * 0.07).sin());
        k::put(c, "dfx_rim", &k::img(k::HALO), (x, y), (s, s), 0.0, [255, 130, 50, 255]);
        if on_gpu { f.gpu.follow(c, (x, y), lunging && !frozen); }
        if !frozen && !on_gpu {
            for _ in 0..4 {
                let a = k::rnd(rng) * tau;
                let h = r * (0.7 + 0.6 * k::rnd(rng));
                let (px, py) = (x + a.cos() * r * 0.92, y + a.sin() * r * 0.92);
                f.corona.emit(P::at(px + a.cos() * h * 0.4, py + a.sin() * h * 0.4).vel(a.cos() * 3.0, a.sin() * 3.0)
                    .life(26.0 + 16.0 * k::rnd(rng)).size(h * 0.45, h).grow(-0.3)
                    // The flame shape stands tip-up; turn it to point out of the rim.
                    .rot(a.to_degrees() + 90.0, 0.0).shape(k::FLAME).rgb([255, 225, 130], [230, 40, 20]).fade_in(0.15));
            }
            if f.t % 3 == 0 {
                let a = k::rnd(rng) * tau;
                f.embers.emit(P::at(x + a.cos() * r, y + a.sin() * r).vel(a.cos() * 6.0, a.sin() * 6.0 - 1.0)
                    .life(50.0).size(30.0, 30.0).drag(0.98).shape(k::DOT).rgb(EMBER, RIM));
            }
        }
        // ── The lunge: a wake of dark corona, a ring where it set off ──
        if lunging && !frozen {
            if !f.was_lunging {
                k::trace("devourer lunge");
                if on_gpu { f.gpu.ring(c, (x, y)); } else { f.embers.emit(P::at(x, y).life(24.0).size(DEVOURER_BODY_SIZE * 1.2, DEVOURER_BODY_SIZE * 1.2).grow(2.4)
                    .shape(k::RING).rgb([255, 200, 120], RIM).fade_in(0.01)); }
            }
            for _ in 0..if on_gpu { 0 } else { 3 } {
                let s = DEVOURER_BODY_SIZE * (0.5 + 0.3 * k::rnd(rng));
                f.smoke.emit(P::at(x + k::rnds(rng) * r * 0.5, y + k::rnds(rng) * r * 0.5).life(36.0).size(s, s).grow(0.8)
                    .rot(k::rnd(rng) * 360.0, k::rnds(rng)).shape(k::SMOKE).rgb(SMOKE_C, [20, 5, 15]).alpha(0.7));
            }
            for _ in 0..if on_gpu { 0 } else { 2 } {
                let a = k::rnd(rng) * tau;
                f.embers.emit(P::at(x + a.cos() * r, y + a.sin() * r).vel(a.cos() * 10.0, a.sin() * 10.0).life(30.0)
                    .size(170.0, 16.0).drag(0.95).shape(k::SPARK).align().rgb([255, 220, 140], RIM));
            }
        }
    } else {
        k::hide(c, "dfx_rim");
        f.gpu.stop(c);
    }
    f.was_lunging = lunging;

    // ── Bolts: black fire ──
    let mut trailed = Vec::new();
    for (i, (bolt_name, glow)) in Fx::bolt_names().iter().enumerate() {
        let bolt = c.get_game_object(bolt_name).filter(|o| o.visible)
            .map(|o| (o.position.0 + o.size.0 * 0.5, o.position.1 + o.size.1 * 0.5, o.rotation));
        let Some((x, y, rot)) = bolt else { k::hide(c, glow); continue };
        let s = BOSS_BOLT_W * (3.2 + 0.3 * (t * 0.8 + i as f32).sin());
        k::put(c, glow, &k::img(k::HALO), (x, y), (s, s), 0.0, [255, 120, 50, 230]);
        if on_gpu {
            trailed.push(Trailed { key: i, at: (x, y), heading: rot });
        } else if !frozen {
            if f.t % 30 == 0 { k::trace("devourer bolt"); }
            let back = (-(rot.to_radians().cos()), -(rot.to_radians().sin()));
            let sm = BOSS_BOLT_W * (1.0 + 0.8 * k::rnd(rng));
            f.smoke.emit(P::at(x + back.0 * BOSS_BOLT_W * 0.5, y + back.1 * BOSS_BOLT_W * 0.5)
                .vel(back.0 * 2.0 + k::rnds(rng), back.1 * 2.0 + k::rnds(rng)).life(30.0).size(sm, sm).grow(1.2)
                .rot(k::rnd(rng) * 360.0, k::rnds(rng) * 2.0).shape(k::SMOKE).rgb([90, 30, 40], [25, 8, 15]).alpha(0.75));
            f.embers.emit(P::at(x + k::rnds(rng) * 30.0, y + k::rnds(rng) * 30.0)
                .vel(back.0 * 5.0 + k::rnds(rng) * 3.0, back.1 * 5.0 + k::rnds(rng) * 3.0).life(22.0 + 10.0 * k::rnd(rng))
                .size(26.0, 26.0).drag(0.96).shape(k::DOT).rgb(EMBER, RIM));
        }
    }

    if on_gpu { f.bolt_trails.track(c, &trailed); }

    // ── The generators' tethers: dark-gold lightning ──
    let mut lines = Vec::new();
    if f.t % 2 == 0 || frozen {
        for i in 0..BOSS_GENERATOR_COUNT {
            let Some((pos, size, rot, vis)) = c.get_game_object(&format!("boss_gen_tether_{i}"))
                .map(|o| (o.position, o.size, o.rotation, o.visible)) else { continue };
            if !vis || size.0 < 20.0 { continue; }
            let d = (rot.to_radians().cos(), rot.to_radians().sin());
            let mid = (pos.0 + size.0 * 0.5, pos.1 + size.1 * 0.5);
            let a = (mid.0 - d.0 * size.0 * 0.5, mid.1 - d.1 * size.0 * 0.5);
            let b = (mid.0 + d.0 * size.0 * 0.5, mid.1 + d.1 * size.0 * 0.5);
            let segs = ((size.0 / 220.0) as usize).clamp(4, 10);
            lines.push((k::bolt_path(a, b, segs, 70.0, rng), 16.0, [255, 200, 110, 230]));
        }
        f.bolts.draw(c, &lines);
    }

    if !frozen { f.corona.step(); f.smoke.step(); f.embers.step(); }
    f.rng = *rng;
    f.corona.draw(c); f.smoke.draw(c); f.embers.draw(c);
}

impl Fx {
    /// `(boss_bolt_{i}, dfx_bolt_glow_{i})` for every pool slot, named once.
    fn bolt_names() -> &'static [(String, String)] {
        static NAMES: OnceLock<Vec<(String, String)>> = OnceLock::new();
        NAMES.get_or_init(|| (0..BOSS_BOLT_POOL_SIZE).map(|i| (format!("boss_bolt_{i}"), format!("dfx_bolt_glow_{i}"))).collect())
    }

    /// Each bolt's black-fire smoke and embers on the GPU, as the pools released them: one smoke
    /// puff and one ember a tick, thrown back from the bolt.
    fn bolt_trails() -> Trails {
        // Back at 2 px a tick, give or take 1 on each axis; 1-1.8 bolt widths, growing 120%.
        let smoke = Spray::new(k::SMOKE).stream(1.0).life((30.0, 30.0)).launch((1.4, 2.6), 180.0, 53.0)
            .size(BOSS_BOLT_W * 1.4, 0.29, 1.2).spin(2.0).tint([90, 30, 40], [25, 8, 15], 0.75, 0.08)
            .behind(BOSS_BOLT_W * 0.5);
        // Back at 5 px a tick, give or take 3; within 30 px of the bolt.
        let ember = Spray::new(k::DOT).stream(1.0).life((22.0, 32.0)).within(30.0).launch((2.5, 7.5), 180.0, 62.0)
            .drag(0.96, (0.0, 0.0)).size(26.0, 0.0, 0.0).tint(EMBER, RIM, 1.0, 0.08);
        // A bolt crosses 16 px a tick: the oldest particle is up to 32 ticks of flight behind it.
        let reach = 2.0 * (BOSS_BOLT_SPEED * 32.0 + BOSS_BOLT_W * 2.0);
        Trails::new("dfx_g_bolt", vec![(smoke, 29), (ember, 31)], reach)
    }
}
