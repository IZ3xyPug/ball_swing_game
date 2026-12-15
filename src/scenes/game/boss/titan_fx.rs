//! titan_fx.rs — the Flare Titan's attacks, solar plasma.
//!
//! A star that throws pieces of itself. Where the Colossus's fire is rock and
//! magma (dull reds, smoke, debris), the Titan's is the surface of a sun —
//! white-gold, liquid, and always moving:
//!
//! * a thrown prominence is a burning plasma head shedding droplets along its
//!   flight;
//! * where it lands it SPLASHES — droplets thrown up and raining back, flame
//!   tongues standing up, a ring of light;
//! * the arc then burns where it lies, flames licking up along its length;
//! * kindling, the star draws its corona in (motes falling to it); flaring,
//!   the solar wind blows out across the arena in streaks.
//!
//! Visual only. The fight calls `arc` and `landed` with what it is drawing.

use quartz::*;
use std::sync::{Arc, Mutex, OnceLock};

use crate::constants::*;
use crate::state::*;
use super::fx_kit::{self as k, P, Pool};
use super::flare_titan::{CLOCK_FLARE, CLOCK_KINDLE, TITAN_CORE_IDX};
use super::gpu_fx::{Anchor, Bursts, Spray, Trailed, Trails};

const HEADS: usize = 8;
const HEAD_NAMES: [&str; HEADS] = ["tfx_head_0", "tfx_head_1", "tfx_head_2", "tfx_head_3", "tfx_head_4", "tfx_head_5", "tfx_head_6", "tfx_head_7"];
const CORE_GLOW: &str = "tfx_core_glow";

struct Fx {
    rng: u64,
    t: u32,
    flames: Pool,
    drops: Pool,
    wind: Pool,
    /// Which arcs have a head in flight this frame (`arc`), and where.
    heads: [Option<(f32, f32)>; HEADS],
    made: bool,
    gpu: TitanGpu,
}

/// The heads' droplets, the burns' flames, the splashes and the core's wind as GPU emitters
/// (`LookOptions::gpu_bursts`). `arc` and `landed` have no canvas: they note what to play,
/// and the next tick plays it.
struct TitanGpu {
    bursts: Bursts,
    splashes: Vec<(f32, f32)>,
    /// Droplets shed behind each head in flight, keyed by arc.
    drops: Trails,
    /// Each head's place and heading this frame (`arc`).
    flights: [Option<Trailed>; HEADS],
    burns: [ArcBurn; HEADS],
    /// The burning arcs this frame (`arc`).
    burning: [Option<ArcPath>; HEADS],
    core: Anchor,
    /// The clock whose wind is playing round the core.
    core_clock: Option<u8>,
    points: Vec<Trailed>,
}

/// Flames and droplets rising off points along one burning arc, which holds still while it
/// burns.
struct ArcBurn {
    anchor: Anchor,
    names: [String; ArcBurn::POINTS * 2],
    path: Option<ArcPath>,
}

impl TitanGpu {
    /// Release points round the core for its wind.
    const WIND_POINTS: usize = 8;
    const KINDLE_NAMES: [&'static str; Self::WIND_POINTS] =
        ["tfx_g_in_0", "tfx_g_in_1", "tfx_g_in_2", "tfx_g_in_3", "tfx_g_in_4", "tfx_g_in_5", "tfx_g_in_6", "tfx_g_in_7"];
    const FLARE_NAMES: [&'static str; Self::WIND_POINTS] =
        ["tfx_g_out_0", "tfx_g_out_1", "tfx_g_out_2", "tfx_g_out_3", "tfx_g_out_4", "tfx_g_out_5", "tfx_g_out_6", "tfx_g_out_7"];

    fn new() -> Self {
        // Three a tick within 60 px of the head, thrown back and sagging as they cool.
        let drop = Spray::new(k::DOT).stream(3.0).within(60.0).launch((0.5, 5.0), 180.0, 120.0).life((24.0, 42.0))
            .size(50.0, 0.4, 0.0).drag(0.97, (0.0, 0.25)).tint([255, 235, 140], [245, 70, 0], 1.0, 0.01);
        Self {
            bursts: Bursts::new("tfx_g_splash", 19),
            splashes: Vec::new(),
            drops: Trails::new("tfx_g_drop", vec![(drop, 19)], 2400.0),
            flights: [None; HEADS],
            burns: std::array::from_fn(ArcBurn::new),
            burning: [None; HEADS],
            core: Anchor::new("tfx_g_core", 27),
            core_clock: None,
            points: Vec::new(),
        }
    }

    /// A prominence landing at `at`: droplets thrown up and raining back, flame tongues, a
    /// ring, a glint and a bloom.
    fn splash(&mut self, c: &mut Canvas, at: (f32, f32)) {
        let r = TITAN_ARC_SPLASH_R;
        let flame = Spray::with_image(Spray::flame_along());
        let sprays = [
            Spray::new(k::DOT).burst(30).launch((14.0, 38.0), 270.0, 160.0).life((40.0, 65.0)).size(46.0, 0.43, 0.0)
                .drag(0.985, (0.0, 0.8)).tint([255, 235, 140], [245, 60, 0], 1.0, 0.01),
            flame.burst(9).within(r * 1.2).launch((5.0, 10.0), 270.0, 25.0).life((26.0, 42.0)).size(180.0, 0.3, -0.3)
                .stretch(30.0).drag(0.97, (0.0, 0.0)).tint([255, 220, 100], [235, 50, 0], 1.0, 0.1),
            Spray::new(k::RING).life((20.0, 20.0)).size(r * 2.5, 0.0, 3.0).tint([255, 250, 220], [255, 140, 40], 1.0, 0.01),
            Spray::new(k::STAR).life((14.0, 14.0)).size(r * 5.0, 0.0, 0.0).tint([255, 255, 240], [255, 190, 90], 1.0, 0.01),
            Spray::new(k::HALO).life((18.0, 18.0)).size(r * 6.0, 0.0, 0.0).tint([255, 220, 140], [255, 120, 40], 0.8, 0.01),
        ];
        self.bursts.fire(c, at, r * 16.0, &sprays);
    }

    /// Play what `arc` and `landed` noted since the last tick; `frozen` releases nothing.
    fn play_arcs(&mut self, c: &mut Canvas, frozen: bool) {
        for at in std::mem::take(&mut self.splashes) {
            self.splash(c, at);
        }
        self.points.clear();
        self.points.extend(self.flights.iter_mut().filter_map(Option::take).filter(|_| !frozen));
        self.drops.track(c, &self.points);
        for (burn, path) in self.burns.iter_mut().zip(&mut self.burning) {
            burn.follow(c, path.take().filter(|_| !frozen));
        }
    }

    /// The core at `at` under `clock`: sparks drawn in while it kindles, blown out while it
    /// flares; none otherwise or while `frozen`.
    fn wind(&mut self, c: &mut Canvas, core: Option<(f32, f32)>, clock: u8, frozen: bool) {
        let wanted = core.filter(|_| !frozen && (clock == CLOCK_KINDLE || clock == CLOCK_FLARE)).map(|_| clock);
        if let Some(at) = core {
            self.core.place(c, at, TITAN_CORE_SIZE * 8.0);
        }
        if wanted == self.core_clock {
            return;
        }
        if let Some(playing) = self.core_clock {
            let names = if playing == CLOCK_KINDLE { &Self::KINDLE_NAMES } else { &Self::FLARE_NAMES };
            names.iter().for_each(|name| c.stop_particles(name));
        }
        self.core_clock = wanted;
        match wanted {
            Some(CLOCK_KINDLE) => self.play_kindle(c),
            Some(_) => self.play_flare(c),
            None => {}
        }
    }

    /// Sparks released 2.6-4.2 core radii out, drawn in at 30-60 px a tick until they reach it.
    fn play_kindle(&self, c: &mut Canvas) {
        let cr = TITAN_CORE_SIZE * 0.5;
        let share = 1.0 / Self::WIND_POINTS as f32;
        let spark = Spray::new(k::SPARK).stream(2.5 * share).within(cr * 0.8).life((cr * 1.6 / 45.0, cr * 3.2 / 45.0))
            .size(18.0, 0.0, 0.0).stretch(4.5).tint([255, 200, 120], [255, 250, 220], 0.9, 0.08);
        for (index, (at, out)) in Spray::round(cr * 3.4, Self::WIND_POINTS).into_iter().enumerate() {
            spark.clone().launch((30.0, 60.0), out + 180.0, 360.0 * share).seed(0x7100 + index as u32)
                .play(c, Self::KINDLE_NAMES[index], &self.core, at);
        }
    }

    /// Long streaks blown out from the core's rim at 70-120 px a tick.
    fn play_flare(&self, c: &mut Canvas) {
        let cr = TITAN_CORE_SIZE * 0.5;
        let share = 1.0 / Self::WIND_POINTS as f32;
        let streak = Spray::new(k::SPARK).stream(4.0 * share).life((28.0, 48.0)).size(26.0, 0.0, 0.0).stretch(8.1)
            .tint([255, 250, 220], [255, 120, 30], 0.8, 0.08);
        for (index, (at, out)) in Spray::round(cr, Self::WIND_POINTS).into_iter().enumerate() {
            streak.clone().launch((70.0, 120.0), out, 360.0 * share).seed(0x7120 + index as u32)
                .play(c, Self::FLARE_NAMES[index], &self.core, at);
        }
    }

    fn clear(&mut self, c: &mut Canvas) {
        self.splashes.clear();
        self.flights = [None; HEADS];
        self.burning = [None; HEADS];
        self.bursts.clear(c);
        self.drops.clear(c);
        self.burns.iter_mut().for_each(|burn| burn.clear(c));
        Self::KINDLE_NAMES.iter().chain(&Self::FLARE_NAMES).for_each(|name| c.remove_particles(name));
        self.core_clock = None;
        self.core.hide(c);
    }
}

impl ArcBurn {
    const POINTS: usize = 4;

    fn new(arc: usize) -> Self {
        let names = std::array::from_fn(|index| format!("tfx_g_burn_{arc}_{index}"));
        Self { anchor: Anchor::new(format!("tfx_g_burn_{arc}"), 19), names, path: None }
    }

    /// The arc burning along `path` this frame, or no longer (`None`).
    fn follow(&mut self, c: &mut Canvas, path: Option<ArcPath>) {
        if path == self.path {
            return;
        }
        if self.path.take().is_some() {
            self.names.iter().for_each(|name| c.stop_particles(name));
        }
        let Some(path) = path else { return };
        self.path = Some(path);
        let mid = path.point(0.5);
        let (dx, dy) = (path.end.0 - path.start.0, path.end.1 - path.start.1);
        let chord = (dx * dx + dy * dy).sqrt();
        self.anchor.place(c, mid, chord * 2.0 + 2000.0);
        let share = 1.0 / Self::POINTS as f32;
        // Two flames a tick along the length, licking up at 4-8 px a tick, 180-380 px tall at
        // their height; a droplet every other tick thrown up and falling back.
        let flame = Spray::with_image(Spray::flame_along()).stream(2.0 * share).within(chord * 0.125).launch((4.0, 8.0), 270.0, 40.0)
            .life((22.0, 36.0)).size(140.0, 0.3, -0.4).stretch(23.0).drag(0.98, (0.0, 0.0))
            .tint([255, 215, 90], [235, 50, 0], 0.95, 0.15);
        let drop = Spray::new(k::DOT).stream(0.5 * share).within(chord * 0.125).launch((6.0, 12.0), 270.0, 50.0).life((30.0, 30.0))
            .size(22.0, 0.0, 0.0).drag(1.0, (0.0, 0.15)).tint([255, 220, 110], [245, 60, 0], 1.0, 0.08);
        for point in 0..Self::POINTS {
            let at = path.point((point as f32 + 0.5) * share);
            let offset = (at.0 - mid.0, at.1 - mid.1);
            let seed = 0x7200 + 2 * point as u32;
            flame.clone().seed(seed).play(c, &self.names[point], &self.anchor, offset);
            drop.clone().seed(seed + 1).play(c, &self.names[Self::POINTS + point], &self.anchor, offset);
        }
    }

    fn clear(&mut self, c: &mut Canvas) {
        self.path = None;
        self.names.iter().for_each(|name| c.remove_particles(name));
        self.anchor.hide(c);
    }
}

fn fx() -> &'static Mutex<Fx> {
    static F: OnceLock<Mutex<Fx>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(Fx {
        rng: 0x7174_4E5,
        t: 0,
        flames: Pool::new("tfx_flame", 90, 19),
        drops: Pool::new("tfx_drop", 90, 19),
        wind: Pool::new("tfx_wind", 70, 27),
        heads: [None; HEADS],
        made: false,
        gpu: TitanGpu::new(),
    }))
}

impl Fx {
    /// The core part's object name, made once.
    fn core_name() -> &'static str {
        static NAME: OnceLock<String> = OnceLock::new();
        NAME.get_or_init(|| format!("titan_part_{TITAN_CORE_IDX}"))
    }

    /// Note arc `i`'s head in flight or its burn for the next tick's emitters.
    fn gpu_arc(&mut self, i: usize, path: &ArcPath, stage: ArcStage, progress: f32) {
        if i >= HEADS {
            return;
        }
        match stage {
            ArcStage::Flight => {
                let at = path.point(progress);
                let back = path.point((progress - 0.03).max(0.0));
                let heading = (at.1 - back.1).atan2(at.0 - back.0).to_degrees();
                self.heads[i] = Some(at);
                self.gpu.flights[i] = Some(Trailed { key: i, at, heading });
            }
            ArcStage::Burn => self.gpu.burning[i] = Some(*path),
            _ => {}
        }
    }
}

/// The fight's prominence `i` this frame: `stage` and `progress` as it
/// draws them.
pub(crate) fn arc(i: usize, path: &ArcPath, stage: ArcStage, progress: f32) {
    let mut f = fx().lock().unwrap();
    if Spray::is_on() {
        f.gpu_arc(i, path, stage, progress);
        return;
    }
    let rng = &mut { f.rng };
    match stage {
        ArcStage::Flight => {
            let at = path.point(progress);
            let back = path.point((progress - 0.03).max(0.0));
            if i < HEADS { f.heads[i] = Some(at); }
            // Droplets shed behind the head, sagging as they cool.
            let (dx, dy) = (at.0 - back.0, at.1 - back.1);
            for _ in 0..3 {
                let s = 30.0 + 40.0 * k::rnd(rng);
                f.drops.emit(P::at(at.0 + k::rnds(rng) * 60.0, at.1 + k::rnds(rng) * 60.0)
                    .vel(-dx * 0.08 + k::rnds(rng) * 3.0, -dy * 0.08 + k::rnds(rng) * 3.0)
                    .life(24.0 + 18.0 * k::rnd(rng)).size(s, s).grav(0.25).drag(0.97).shape(k::DOT)
                    .rgb([255, 235, 140], [245, 70, 0]).fade_in(0.01));
            }
        }
        ArcStage::Burn => {
            // Flames licking up along the length, dying with the burn.
            for _ in 0..2 {
                let at = path.point(k::rnd(rng));
                let h = (180.0 + 200.0 * k::rnd(rng)) * (0.4 + 0.6 * progress);
                f.flames.emit(P::at(at.0 + k::rnds(rng) * 30.0, at.1).vel(k::rnds(rng) * 1.5, -4.0 - 4.0 * k::rnd(rng))
                    .life(22.0 + 14.0 * k::rnd(rng)).size(h * 0.5, h).grow(-0.4).drag(0.98).shape(k::FLAME)
                    .rgb([255, 215, 90], [235, 50, 0]).alpha(0.95).fade_in(0.15));
            }
            if k::rnd(rng) < 0.5 {
                let at = path.point(k::rnd(rng));
                f.drops.emit(P::at(at.0, at.1).vel(k::rnds(rng) * 3.0, -6.0 - 6.0 * k::rnd(rng)).life(30.0)
                    .size(22.0, 22.0).grav(0.15).shape(k::DOT).rgb([255, 220, 110], [245, 60, 0]));
            }
        }
        _ => {}
    }
    f.rng = *rng;
}

/// A prominence landing at `at`: the splash.
pub(crate) fn landed(at: (f32, f32)) {
    k::trace("titan splash");
    let mut f = fx().lock().unwrap();
    if Spray::is_on() {
        f.gpu.splashes.push(at);
        return;
    }
    let rng = &mut { f.rng };
    let r = TITAN_ARC_SPLASH_R;
    // Droplets thrown up and raining back down.
    for _ in 0..30 {
        let a = -std::f32::consts::FRAC_PI_2 + k::rnds(rng) * 1.4;
        let sp = 14.0 + 24.0 * k::rnd(rng);
        let s = 26.0 + 40.0 * k::rnd(rng);
        f.drops.emit(P::at(at.0, at.1).vel(a.cos() * sp, a.sin() * sp).life(40.0 + 25.0 * k::rnd(rng))
            .size(s, s).grav(0.8).drag(0.985).shape(k::DOT).rgb([255, 235, 140], [245, 60, 0]).fade_in(0.01));
    }
    // Flame tongues standing up out of it.
    for _ in 0..9 {
        let h = 260.0 + 280.0 * k::rnd(rng);
        f.flames.emit(P::at(at.0 + k::rnds(rng) * r * 1.2, at.1 - h * 0.3).vel(k::rnds(rng) * 2.0, -5.0 - 5.0 * k::rnd(rng))
            .life(26.0 + 16.0 * k::rnd(rng)).size(h * 0.45, h).grow(-0.3).drag(0.97).shape(k::FLAME)
            .rgb([255, 220, 100], [235, 50, 0]).fade_in(0.1));
    }
    // A ring of light, a glint, a bloom.
    f.drops.emit(P::at(at.0, at.1).life(20.0).size(r * 2.5, r * 2.5).grow(3.0).shape(k::RING)
        .rgb([255, 250, 220], [255, 140, 40]).fade_in(0.01));
    f.drops.emit(P::at(at.0, at.1).life(14.0).size(r * 5.0, r * 5.0).shape(k::STAR)
        .rgb([255, 255, 240], [255, 190, 90]).fade_in(0.01));
    f.drops.emit(P::at(at.0, at.1).life(18.0).size(r * 6.0, r * 6.0).shape(k::HALO)
        .rgb([255, 220, 140], [255, 120, 40]).alpha(0.8).fade_in(0.01));
    f.rng = *rng;
}

/// Every boss frame (after the fight's own tick, so `arc` has run).
pub(crate) fn tick(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (on, frozen, clock, clock_left) = {
        let s = st.lock().unwrap();
        (s.boss_active && s.boss_kind == BossKind::FlareTitan, super::phase_cine_active(&s),
         s.titan_clock, s.titan_clock_ticks)
    };
    let mut guard = fx().lock().unwrap();
    let f = &mut *guard;
    if !on {
        if f.made {
            f.made = false;
            f.flames.clear(c); f.drops.clear(c); f.wind.clear(c);
            f.gpu.clear(c);
            for name in HEAD_NAMES { k::hide(c, name); }
            k::hide(c, CORE_GLOW);
        }
        return;
    }
    if !f.made {
        f.made = true;
        for name in HEAD_NAMES { k::ensure(c, name, 19); }
        k::ensure(c, CORE_GLOW, 19);
    }
    let on_gpu = Spray::is_on();
    if on_gpu { f.gpu.play_arcs(c, frozen); }
    if !frozen { f.t = f.t.wrapping_add(1); }
    let t = f.t as f32;
    let rng = &mut { f.rng };
    let tau = std::f32::consts::TAU;

    // ── Heads in flight: a burning plasma ball ──
    for (i, name) in HEAD_NAMES.iter().enumerate() {
        match f.heads[i].take() {
            Some(at) => {
                let s = TITAN_ARC_HEAD_R * 3.2 * (1.0 + 0.08 * (t * 0.9 + i as f32).sin());
                k::put(c, name, &k::img(k::HALO), at, (s, s), 0.0, [255, 210, 120, 230]);
            }
            None => k::hide(c, name),
        }
    }

    // ── The corona: drawn in while kindling, blown out while flaring ──
    let core = c.get_game_object(Fx::core_name()).filter(|o| o.visible)
        .map(|o| (o.position.0 + o.size.0 * 0.5, o.position.1 + o.size.1 * 0.5));
    if on_gpu { f.gpu.wind(c, core, clock, frozen); }
    let cr = TITAN_CORE_SIZE * 0.5;
    match (core, clock) {
        (Some((x, y)), CLOCK_KINDLE) => {
            let kk = 1.0 - clock_left as f32 / TITAN_KINDLE_TICKS.max(1) as f32;
            let s = TITAN_CORE_SIZE * (1.6 + 0.6 * kk);
            k::put(c, CORE_GLOW, &k::img(k::HALO), (x, y), (s, s), 0.0, [255, 200, 110, (120.0 + 120.0 * kk) as u8]);
            if !frozen && !on_gpu {
                for _ in 0..(1 + (kk * 3.0) as usize) {
                    let a = k::rnd(rng) * tau;
                    let rr = cr * (2.6 + 1.6 * k::rnd(rng));
                    let sp = 30.0 + 30.0 * kk;
                    f.wind.emit(P::at(x + a.cos() * rr, y + a.sin() * rr).vel(-a.cos() * sp, -a.sin() * sp)
                        .life((rr - cr) / sp).size(220.0, 18.0).shape(k::SPARK).align()
                        .rgb([255, 200, 120], [255, 250, 220]).alpha(0.9));
                }
            }
        }
        (Some((x, y)), CLOCK_FLARE) => {
            let pulse = 0.85 + 0.15 * (t * 0.5).sin();
            let s = TITAN_CORE_SIZE * 2.8 * pulse;
            k::put(c, CORE_GLOW, &k::img(k::HALO), (x, y), (s, s), 0.0, [255, 230, 160, 255]);
            if !frozen {
                if f.t % 20 == 0 { k::trace("titan flare wind"); }
            }
            if !frozen && !on_gpu {
                for _ in 0..4 {
                    let a = k::rnd(rng) * tau;
                    let sp = 70.0 + 50.0 * k::rnd(rng);
                    f.wind.emit(P::at(x + a.cos() * cr, y + a.sin() * cr).vel(a.cos() * sp, a.sin() * sp)
                        .life(28.0 + 20.0 * k::rnd(rng)).size(600.0 + 400.0 * k::rnd(rng), 26.0).shape(k::SPARK).align()
                        .rgb([255, 250, 220], [255, 120, 30]).alpha(0.8));
                }
            }
        }
        _ => k::hide(c, CORE_GLOW),
    }

    if !frozen { f.flames.step(); f.drops.step(); f.wind.step(); }
    f.rng = *rng;
    f.wind.draw(c); f.flames.draw(c); f.drops.draw(c);
}
