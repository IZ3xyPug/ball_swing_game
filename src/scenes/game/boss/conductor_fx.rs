//! conductor_fx.rs — the Conductor's attacks, neon sound.
//!
//! A fight played to a bar, so its attacks look like music made visible:
//! synthwave neon, cyan and magenta, everything on the beat.
//!
//! * a bar-line wave is a wall of sound: a glowing waveform aura round the
//!   band, notes and equaliser blips shed in its wake;
//! * the equaliser guard's arcs throw notes and sparks out of the quadrant
//!   they fire in, the louder the further;
//! * the downbeat rings out twice more, cyan then magenta.
//!
//! Visual only: it reads where the fight puts things and never changes them.

use quartz::*;
use std::sync::{Arc, Mutex, OnceLock};

use crate::constants::*;
use crate::state::*;
use super::fx_kit::{self as k, Img, P, Pool};
use super::gpu_fx::{Bursts, Spray, Trailed, Trails};

const CYAN: [u8; 3] = [90, 240, 255];
const MAGENTA: [u8; 3] = [255, 80, 210];
const WHITE: [u8; 3] = [250, 250, 255];
const SLOTS: [&str; 4] = ["conductor_bar_0_top", "conductor_bar_0_bot", "conductor_bar_1_top", "conductor_bar_1_bot"];
const AURAS: [&str; 4] = ["nfx_aura_0", "nfx_aura_1", "nfx_aura_2", "nfx_aura_3"];

struct Fx {
    rng: u64,
    t: u32,
    notes: Pool,
    sparks: Pool,
    /// Each slot's x last frame, to know which way it is going.
    prev_x: [Option<f32>; 4],
    last_eq: [f32; 4],
    ring_was: bool,
    made: bool,
    gpu: ConductorGpu,
}

/// The notes and equaliser blips shed behind each bar, the guard's quadrant bursts and the
/// downbeat's rings as GPU emitters (`LookOptions::gpu_bursts`).
struct ConductorGpu {
    /// Shed along each moving bar, keyed by slot; one trail set per colour pair.
    wakes: [Trails; 2],
    bursts: Bursts,
    points: Vec<Trailed>,
}

impl ConductorGpu {
    fn new() -> Self {
        let along = CONDUCTOR_BAR_SEG_H;
        let wakes = [(CYAN, MAGENTA, 0), (MAGENTA, CYAN, 1)].map(|(birth, death, pair)| {
            // Notes: 0.6 a tick, drifting back at 6-12 px a tick and floating up, 180-320 tall.
            let note = Spray::with_image(Self::note_img()).stream(0.3).life((40.0, 60.0)).launch((6.0, 13.0), 200.0, 30.0)
                .size(250.0, 0.28, 0.0).spin(1.0).drag(0.97, (0.0, 0.0)).tint(birth, death, 1.0, 0.1);
            // Blips: 3 a tick, upright bars 120-380 tall flicking back at 10 px a tick.
            let blip = Spray::with_image(Self::blip_img()).stream(1.5).life((10.0, 18.0)).launch((10.0, 10.0), 180.0, 0.0)
                .size(250.0, 0.52, 0.0).tint(birth, death, 1.0, 0.01);
            let (note, blip) = (note.within_box(60.0, along), blip.within_box(400.0, along));
            Trails::new(&format!("nfx_g_wake_{pair}"), vec![(note, 31), (blip, 30)], along * 2.0 + 2000.0)
        });
        Self { wakes, bursts: Bursts::new("nfx_g_burst", 30), points: Vec::new() }
    }

    /// The eighth note, unsquashed in a square.
    fn note_img() -> Img {
        static BOXED: OnceLock<Img> = OnceLock::new();
        k::cached(&BOXED, || Spray::boxed(k::img(k::NOTE).as_ref(), 48, 64))
    }

    /// The streak stood upright, as thin as the pool drew it (26 across 250).
    fn blip_img() -> Img {
        static BOXED: OnceLock<Img> = OnceLock::new();
        k::cached(&BOXED, || Spray::boxed(&image::imageops::rotate90(k::img(k::SPARK).as_ref()), 13, 128))
    }

    /// The bars on screen this tick: slot, centre and the way it moves (+1 right, -1 left).
    fn wakes(&mut self, c: &mut Canvas, bars: &[(usize, (f32, f32), f32)]) {
        for (pair, wake) in self.wakes.iter_mut().enumerate() {
            self.points.clear();
            let mine = bars.iter().filter(|(slot, _, dir)| slot % 2 == pair && *dir != 0.0);
            self.points.extend(mine.map(|&(slot, at, dir)| Trailed { key: slot, at, heading: if dir > 0.0 { 0.0 } else { 180.0 } }));
            wake.track(c, &self.points);
        }
    }

    /// The guard's quadrant `q` firing at `level`: notes and streaks thrown out from `at` along
    /// `out` degrees.
    fn quadrant(&mut self, c: &mut Canvas, at: (f32, f32), out: f32, level: f32) {
        let count = (10.0 + 14.0 * level).round();
        let speed = (26.0, 26.0 + 30.0 * level);
        let sprays = [
            Spray::with_image(Self::note_img()).burst((count * 0.4).round() as u32).launch(speed, out, 80.0).life((34.0, 34.0))
                .size(260.0, 0.23, 0.0).spin(2.0).drag(0.95, (0.0, 0.0)).tint(WHITE, CYAN, 1.0, 0.05),
            Spray::new(k::SPARK).burst((count * 0.6).round() as u32).launch((speed.0 * 1.4, speed.1 * 1.4), out, 80.0)
                .life((18.0, 28.0)).size(18.0, 0.0, 0.0).stretch(5.5).drag(0.94, (0.0, 0.0)).tint(CYAN, MAGENTA, 1.0, 0.08),
        ];
        self.bursts.fire(c, at, 6000.0, &sprays);
    }

    /// The downbeat: two rings, cyan then magenta.
    fn downbeat(&mut self, c: &mut Canvas, at: (f32, f32)) {
        let d = CONDUCTOR_CORE_SIZE * 1.4;
        let sprays = [
            Spray::new(k::RING).life((30.0, 30.0)).size(d, 0.0, 3.5).tint(CYAN, MAGENTA, 1.0, 0.01),
            Spray::new(k::RING).life((40.0, 40.0)).size(d * 0.8, 0.0, 4.5).tint(MAGENTA, CYAN, 0.7, 0.2),
        ];
        self.bursts.fire(c, at, d * 6.0, &sprays);
    }

    fn clear(&mut self, c: &mut Canvas) {
        self.wakes.iter_mut().for_each(|wake| wake.clear(c));
        self.bursts.clear(c);
    }
}

fn fx() -> &'static Mutex<Fx> {
    static F: OnceLock<Mutex<Fx>> = OnceLock::new();
    F.get_or_init(|| Mutex::new(Fx {
        rng: 0xC0_4D_0C7,
        t: 0,
        notes: Pool::new("nfx_note", 70, 31),
        sparks: Pool::new("nfx_spark", 110, 30),
        prev_x: [None; 4],
        last_eq: [0.0; 4],
        ring_was: false,
        made: false,
        gpu: ConductorGpu::new(),
    }))
}

fn neon(rng: &mut u64) -> ([u8; 3], [u8; 3]) {
    if k::rnd(rng) < 0.5 { (CYAN, MAGENTA) } else { (MAGENTA, CYAN) }
}

/// Every boss frame (after the fight's own tick).
pub(crate) fn tick(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (on, frozen, eq) = {
        let s = st.lock().unwrap();
        (s.boss_active && s.boss_kind == BossKind::Conductor, super::phase_cine_active(&s), s.conductor_eq)
    };
    let mut guard = fx().lock().unwrap();
    let f = &mut *guard;
    if !on {
        if f.made {
            f.made = false;
            f.notes.clear(c); f.sparks.clear(c);
            f.gpu.clear(c);
            for name in AURAS { k::hide(c, name); }
        }
        f.prev_x = [None; 4];
        return;
    }
    if !f.made {
        f.made = true;
        for name in AURAS { k::ensure(c, name, 28); }
    }
    if !frozen { f.t = f.t.wrapping_add(1); }
    let t = f.t as f32;
    let rng = &mut { f.rng };
    let on_gpu = Spray::is_on();
    let mut bars = [(0, (0.0, 0.0), 0.0); 4];
    let mut bar_count = 0;

    // ── Bar-line waves: walls of sound ──
    for (i, slot) in SLOTS.iter().enumerate() {
        let bar = c.get_game_object(slot).filter(|o| o.visible).map(|o| (o.position, o.size));
        let Some((pos, size)) = bar else {
            k::hide(c, AURAS[i]);
            f.prev_x[i] = None;
            continue;
        };
        let x = pos.0 + size.0 * 0.5;
        let (top, bot) = (pos.1, pos.1 + size.1);
        let dir = match f.prev_x[i] { Some(px) if (x - px).abs() > 0.1 => (x - px).signum(), _ => 0.0 };
        f.prev_x[i] = Some(x);
        // The aura: a soft neon glow round the band, throbbing.
        let throb = 0.75 + 0.25 * (t * 0.45 + i as f32).sin();
        let col = if i % 2 == 0 { CYAN } else { MAGENTA };
        k::strip(c, AURAS[i], &k::glow_band(), (x, top), (x, bot), size.0 * 9.0,
                 [col[0], col[1], col[2], (200.0 * throb) as u8]);
        if !frozen && on_gpu {
            bars[bar_count] = (i, (x - dir * size.0 * 2.0, (top + bot) * 0.5), dir);
            bar_count += 1;
        }
        if !frozen && f.t % 20 == 0 { k::trace("conductor wave"); }
        if !frozen && !on_gpu {
            // Notes shed in its wake, drifting back and floating up.
            if k::rnd(rng) < 0.6 {
                let y = top + k::rnd(rng) * (bot - top);
                let s = 180.0 + 140.0 * k::rnd(rng);
                let (a, b) = neon(rng);
                f.notes.emit(P::at(x - dir * size.0 * 2.0, y).vel(-dir * (6.0 + 6.0 * k::rnd(rng)), -2.0 - 3.0 * k::rnd(rng))
                    .life(40.0 + 20.0 * k::rnd(rng)).size(s * 0.75, s).rot(k::rnds(rng) * 15.0, k::rnds(rng) * 1.0)
                    .drag(0.97).shape(k::NOTE).rgb(a, b).fade_in(0.1));
            }
            // Equaliser blips: short upright bars flicking off the band.
            for _ in 0..3 {
                let y = top + k::rnd(rng) * (bot - top);
                let h = 120.0 + 260.0 * k::rnd(rng);
                let (a, b) = neon(rng);
                f.sparks.emit(P::at(x - dir * (size.0 * 1.5 + 200.0 * k::rnd(rng)), y).vel(-dir * 10.0, 0.0)
                    .life(10.0 + 8.0 * k::rnd(rng)).size(h, 26.0).rot(90.0, 0.0).shape(k::SPARK).rgb(a, b).fade_in(0.01));
            }
        }
    }

    if on_gpu { f.gpu.wakes(c, &bars[..bar_count]); }

    // ── The equaliser guard: notes thrown from the quadrant that fires ──
    let core = c.get_game_object("conductor_core").filter(|o| o.visible)
        .map(|o| (o.position.0 + o.size.0 * 0.5, o.position.1 + o.size.1 * 0.5));
    if let Some((cx, cy)) = core {
        if !frozen {
            for q in 0..4 {
                // A fresh push: this quadrant's level jumped this frame.
                if eq[q] > f.last_eq[q] + 0.2 {
                    k::trace("conductor eq");
                    let mid = q as f32 * std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_4 - std::f32::consts::PI;
                    if on_gpu {
                        let r0 = CONDUCTOR_CORE_SIZE * 0.6;
                        f.gpu.quadrant(c, (cx + mid.cos() * r0, cy + mid.sin() * r0), mid.to_degrees(), eq[q]);
                        continue;
                    }
                    let n = (10.0 + 14.0 * eq[q]) as usize;
                    for _ in 0..n {
                        let a = mid + k::rnds(rng) * 0.7;
                        let r0 = CONDUCTOR_CORE_SIZE * 0.6;
                        let sp = 26.0 + 30.0 * k::rnd(rng) * eq[q];
                        let (ca, cb) = neon(rng);
                        if k::rnd(rng) < 0.4 {
                            let s = 200.0 + 120.0 * k::rnd(rng);
                            f.notes.emit(P::at(cx + a.cos() * r0, cy + a.sin() * r0).vel(a.cos() * sp, a.sin() * sp)
                                .life(34.0).size(s * 0.75, s).rot(k::rnds(rng) * 20.0, k::rnds(rng) * 2.0).drag(0.95)
                                .shape(k::NOTE).rgb(WHITE, ca).fade_in(0.05));
                        } else {
                            f.sparks.emit(P::at(cx + a.cos() * r0, cy + a.sin() * r0).vel(a.cos() * sp * 1.4, a.sin() * sp * 1.4)
                                .life(18.0 + 10.0 * k::rnd(rng)).size(240.0, 18.0).drag(0.94).shape(k::SPARK).align()
                                .rgb(ca, cb));
                        }
                    }
                }
            }
        }
        // ── The downbeat: two more rings, cyan then magenta ──
        let ring = c.get_game_object("conductor_beat_ring").map_or(false, |o| o.visible);
        if ring && !f.ring_was && !frozen && on_gpu {
            f.gpu.downbeat(c, (cx, cy));
        } else if ring && !f.ring_was && !frozen {
            let d = CONDUCTOR_CORE_SIZE * 1.4;
            f.sparks.emit(P::at(cx, cy).life(30.0).size(d, d).grow(3.5).shape(k::RING).rgb(CYAN, MAGENTA).fade_in(0.01));
            f.sparks.emit(P::at(cx, cy).life(40.0).size(d * 0.8, d * 0.8).grow(4.5).shape(k::RING).rgb(MAGENTA, CYAN)
                .alpha(0.7).fade_in(0.2));
        }
        f.ring_was = ring;
    }
    f.last_eq = eq;

    if !frozen { f.notes.step(); f.sparks.step(); }
    f.rng = *rng;
    f.sparks.draw(c); f.notes.draw(c);
}
