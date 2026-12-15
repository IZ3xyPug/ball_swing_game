//! serpent_fx.rs — the Serpent's attacks, void energy.
//!
//! The Serpent swims through rifts, so its attacks are made of the void it
//! swims in — dark at the heart, burning violet at the rim:
//!
//! * the spine it lashes and sweeps with is a ribbon of void (a black core in
//!   a violet sheath) that leaves fading afterimages along its swing and
//!   crackles with glints;
//! * its rifts drag motes spiralling in under a turning violet ring, and an
//!   eruption bursts out of one in a spray of void shards;
//! * the launched tail streaks a trail of violet plasma.
//!
//! Visual only: it reads where the fight puts things and never changes them.

use quartz::*;
use std::sync::{Arc, Mutex, OnceLock};

use crate::constants::*;
use crate::state::*;
use super::fx_kit::{self as k, Img, P, Pool};
use super::gpu_fx::{Anchor, Bursts, Spray, Trailed, Trails};

const RIFTS: usize = 2;
const RIFT_NAMES: [&str; RIFTS] = ["serpent_rift_0", "serpent_rift_1"];
const RIM_NAMES: [[&str; 2]; RIFTS] = [["sfx_rim_0_0", "sfx_rim_0_1"], ["sfx_rim_1_0", "sfx_rim_1_1"]];

struct Fx {
    rng: u64,
    t: u32,
    /// Afterimages of the spine (its own ribbon art).
    ghosts: Pool,
    /// Glints, sparks, motes, shards.
    sparks: Pool,
    last_phase: Option<RiftPhase>,
    made: bool,
    gpu: SerpentGpu,
}

/// The eruptions, the spine's glints and end sparks, the rifts' motes and the tail's trail as
/// GPU emitters (`LookOptions::gpu_bursts`). The spine's afterimages stay in their pool: each
/// is the whole ribbon, far longer than wide, which a square particle cannot draw.
struct SerpentGpu {
    bursts: Bursts,
    /// Glints crackling along the live spine, laid along it as it swings.
    glint_bar: Anchor,
    is_spine_live: bool,
    /// Sparks shed sideways off both ends of the spine.
    ends: Trails,
    motes: [RiftMotes; RIFTS],
    tail: Trails,
    points: Vec<Trailed>,
}

/// Motes spiralling into one rift from points round it. The rift grows as it charges, so the
/// points' ring and the motes' lives follow its size: a size a fifth off the one played starts
/// a fresh set beside the old, which lives out its motes.
struct RiftMotes {
    anchor: Anchor,
    names: [[String; RiftMotes::POINTS]; 2],
    set: usize,
    played_r: Option<f32>,
    sweep: f32,
}

impl SerpentGpu {
    const GLINTS: &'static str = "sfx_g_glints";

    fn new() -> Self {
        // Thrown off to the side at 14-30 px a tick, give or take 6; 140 px long at 22.
        let side_spark = |direction: f32| Spray::new(k::SPARK).stream(0.5).life((16.0, 26.0)).launch((14.0, 30.0), direction, 30.0)
            .size(14.0, 0.0, 0.0).stretch(5.7).drag(0.92, (0.0, 0.0)).tint([235, 210, 255], [110, 40, 230], 1.0, 0.08);
        let reach = 2.0 * 30.0 * 26.0;
        // Drifting at up to 2 px a tick, within 40 px of the tail, shrinking by half.
        let plasma = Spray::new(k::DOT).stream(2.0).life((26.0, 36.0)).within(40.0).launch((0.0, 2.8), 0.0, 360.0)
            .size(95.0, 0.37, -0.5).tint([220, 190, 255], [80, 20, 180], 1.0, 0.01);
        Self {
            bursts: Bursts::new("sfx_g_burst", 31),
            glint_bar: Anchor::new("sfx_g_spine", 31),
            is_spine_live: false,
            ends: Trails::new("sfx_g_end", vec![(side_spark(90.0), 31), (side_spark(270.0), 31)], reach),
            motes: [RiftMotes::new(0, 1.0), RiftMotes::new(1, -1.0)],
            tail: Trails::new("sfx_g_tail", vec![(plasma, 31)], 1600.0),
            points: Vec::new(),
        }
    }

    /// Void shards bursting out of a rift at `at`.
    fn erupt(&mut self, c: &mut Canvas, at: (f32, f32)) {
        let sprays = [
            Spray::new(k::SHARD).burst(30).launch((24.0, 58.0), 0.0, 360.0).life((30.0, 50.0)).size(185.0, 0.4, 0.0)
                .stretch(1.5).spin(10.0).drag(0.95, (0.0, 0.0)).tint([225, 190, 255], [70, 20, 140], 1.0, 0.01),
            Spray::new(k::RING).life((22.0, 22.0)).size(SERPENT_RIFT_R * 2.2, 0.0, 2.4).tint([235, 200, 255], [120, 50, 230], 1.0, 0.01),
            Spray::new(k::HALO).life((14.0, 14.0)).size(SERPENT_RIFT_R * 2.6, 0.0, 0.0).tint([200, 150, 255], [90, 30, 200], 0.8, 0.01),
        ];
        self.bursts.fire(c, at, 4000.0, &sprays);
    }

    /// The spine `size` long at `mid`, turned `rot`; `live` while it hurts and the fight runs.
    fn spine(&mut self, c: &mut Canvas, spine: Option<((f32, f32), (f32, f32), f32)>, live: bool) {
        self.points.clear();
        let Some((mid, size, rot)) = spine.filter(|_| live) else {
            if self.is_spine_live {
                self.is_spine_live = false;
                c.stop_particles(Self::GLINTS);
            }
            self.ends.track(c, &self.points);
            return;
        };
        self.glint_bar.place(c, mid, size.0 + 400.0);
        self.glint_bar.turn(c, rot);
        if !self.is_spine_live {
            self.is_spine_live = true;
            Spray::new(k::STAR).stream(2.0).along(size.0).life((10.0, 18.0)).size(115.0, 0.4, 0.0)
                .tint([245, 225, 255], [150, 80, 255], 1.0, 0.01).play(c, Self::GLINTS, &self.glint_bar, (0.0, 0.0));
        }
        let (sin, cos) = rot.to_radians().sin_cos();
        for (key, end) in [-0.5f32, 0.5].into_iter().enumerate() {
            let at = (mid.0 + cos * size.0 * end, mid.1 + sin * size.0 * end);
            self.points.push(Trailed { key, at, heading: rot });
        }
        self.ends.track(c, &self.points);
    }

    /// The tail at `at` while it is out.
    fn tail(&mut self, c: &mut Canvas, at: Option<(f32, f32)>) {
        self.points.clear();
        self.points.extend(at.map(|at| Trailed { key: 0, at, heading: 0.0 }));
        self.tail.track(c, &self.points);
    }

    fn clear(&mut self, c: &mut Canvas) {
        self.bursts.clear(c);
        self.is_spine_live = false;
        c.remove_particles(Self::GLINTS);
        self.glint_bar.hide(c);
        self.ends.clear(c);
        self.tail.clear(c);
        self.motes.iter_mut().for_each(|motes| motes.clear(c));
    }
}

impl RiftMotes {
    const POINTS: usize = 6;

    fn new(rift: usize, sweep: f32) -> Self {
        let names = std::array::from_fn(|set| std::array::from_fn(|point| format!("sfx_g_mote_{rift}_{set}_{point}")));
        Self { anchor: Anchor::new(format!("sfx_g_rift_{rift}"), 31), names, set: 0, played_r: None, sweep }
    }

    /// The rift at `at`, `r` its radius, or gone or held still (`None`).
    fn follow(&mut self, c: &mut Canvas, rift: Option<((f32, f32), f32)>) {
        let Some((at, r)) = rift else {
            self.stop(c);
            return;
        };
        self.anchor.place(c, at, r * 6.0);
        if self.played_r.is_some_and(|played| (r - played).abs() < played * 0.2) {
            return;
        }
        self.stop(c);
        self.set = 1 - self.set;
        self.played_r = Some(r);
        // Released 1.8-2.6 radii out, one every other tick; inward and round at 22 px a tick
        // each way, living just long enough to fall into the rift (`rr / 32` ticks).
        let mote = Spray::new(k::SPARK).stream(0.5 / Self::POINTS as f32).life((r * 1.8 / 32.0, r * 2.6 / 32.0))
            .within(r * 0.4).size(12.0, 0.0, 0.0).stretch(4.4).tint([200, 180, 255], [255, 255, 255], 0.9, 0.08);
        let share = 360.0 / Self::POINTS as f32;
        for (point, (offset, out)) in Spray::round(r * 2.2, Self::POINTS).into_iter().enumerate() {
            let inward = out + 135.0 * self.sweep;
            mote.clone().launch((31.1, 31.1), inward, share).seed(0x5E00 + point as u32)
                .play(c, &self.names[self.set][point], &self.anchor, offset);
        }
    }

    fn stop(&mut self, c: &mut Canvas) {
        if self.played_r.take().is_some() {
            self.names[self.set].iter().for_each(|name| c.stop_particles(name));
        }
    }

    fn clear(&mut self, c: &mut Canvas) {
        self.played_r = None;
        self.names.iter().flatten().for_each(|name| c.remove_particles(name));
        self.anchor.hide(c);
    }
}

fn fx() -> &'static Mutex<Fx> {
    static F: OnceLock<Mutex<Fx>> = OnceLock::new();
    F.get_or_init(|| {
        let mut ghosts = Pool::new("sfx_ghost", 24, 28);
        ghosts.extra = vec![ribbon_img()];
        Mutex::new(Fx {
            rng: 0x5E4_9E17,
            t: 0,
            ghosts,
            sparks: Pool::new("sfx_spark", 110, 31),
            last_phase: None,
            made: false,
            gpu: SerpentGpu::new(),
        })
    })
}

/// The spine across its width: a black-violet core, a burning violet rim.
fn ribbon_img() -> Img {
    static I: OnceLock<Img> = OnceLock::new();
    k::cached(&I, || k::band(&[
        (0.0, [20.0, 0.0, 40.0, 255.0]), (0.28, [45.0, 5.0, 90.0, 255.0]),
        (0.55, [210.0, 140.0, 255.0, 255.0]), (0.66, [250.0, 225.0, 255.0, 255.0]),
        (0.8, [150.0, 70.0, 255.0, 140.0]), (1.0, [90.0, 30.0, 200.0, 0.0]),
    ]))
}

/// A rift's turning rim: a broken violet ring (three arcs), so its spin shows.
fn rim_img() -> Img {
    static I: OnceLock<Img> = OnceLock::new();
    k::cached(&I, || {
        let n = 256u32;
        image::RgbaImage::from_fn(n, n, |x, y| {
            let (fx, fy) = ((x as f32 + 0.5) / n as f32 * 2.0 - 1.0, (y as f32 + 0.5) / n as f32 * 2.0 - 1.0);
            let d = (fx * fx + fy * fy).sqrt();
            let ang = fy.atan2(fx);
            let arcs = (0.5 + 0.5 * (ang * 3.0).sin()).powf(2.0);
            let ring = (1.0 - ((d - 0.86) / 0.1).abs()).clamp(0.0, 1.0);
            let a = ring * (0.25 + 0.75 * arcs);
            let hot = ring.powf(3.0);
            image::Rgba([(170.0 + 85.0 * hot) as u8, (90.0 + 150.0 * hot) as u8, 255, (a * 255.0) as u8])
        })
    })
}

fn ensure(c: &mut Canvas) {
    for name in RIM_NAMES.iter().flatten() {
        if c.get_game_object(name).is_none() {
            c.add_game_object((*name).to_owned(), k::quad(name, 31));
        }
    }
}

/// Void shards bursting out of a rift.
fn erupt(f: &mut Fx, at: (f32, f32), rng: &mut u64) {
    k::trace("serpent eruption");
    let tau = std::f32::consts::TAU;
    for _ in 0..30 {
        let a = k::rnd(rng) * tau;
        let sp = 24.0 + 34.0 * k::rnd(rng);
        let s = 110.0 + 150.0 * k::rnd(rng);
        f.sparks.emit(P::at(at.0, at.1).vel(a.cos() * sp, a.sin() * sp).life(30.0 + 20.0 * k::rnd(rng))
            .size(s * 0.5, s).rot(a.to_degrees() + 90.0, k::rnds(rng) * 10.0).drag(0.95).shape(k::SHARD)
            .rgb([225, 190, 255], [70, 20, 140]).fade_in(0.01));
    }
    f.sparks.emit(P::at(at.0, at.1).life(22.0).size(SERPENT_RIFT_R * 2.2, SERPENT_RIFT_R * 2.2).grow(2.4)
        .shape(k::RING).rgb([235, 200, 255], [120, 50, 230]).fade_in(0.01));
    f.sparks.emit(P::at(at.0, at.1).life(14.0).size(SERPENT_RIFT_R * 2.6, SERPENT_RIFT_R * 2.6)
        .shape(k::HALO).rgb([200, 150, 255], [90, 30, 200]).alpha(0.8).fade_in(0.01));
}

/// Every boss frame (after the fight's own tick).
pub(crate) fn tick(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let (on, frozen, phase, hole, next, tail_out, tail_pos) = {
        let s = st.lock().unwrap();
        (s.boss_active && s.boss_kind == BossKind::Serpent, super::phase_cine_active(&s),
         s.serpent_rift_phase, s.serpent_hole, s.serpent_next_hole, s.serpent_tail_out, s.serpent_tail_pos)
    };
    let mut guard = fx().lock().unwrap();
    let f = &mut *guard;
    if !on {
        if f.made {
            f.made = false;
            f.ghosts.clear(c); f.sparks.clear(c);
            f.gpu.clear(c);
            for name in RIM_NAMES.iter().flatten() { k::hide(c, name); }
        }
        f.last_phase = None;
        return;
    }
    if !f.made { f.made = true; ensure(c); }
    if !frozen { f.t = f.t.wrapping_add(1); }
    let t = f.t as f32;
    let on_gpu = Spray::is_on();
    let rng = &mut { f.rng };
    let tau = std::f32::consts::TAU;

    // ── The spine: a void ribbon, afterimages, glints ──
    let mut spine = None;
    let mut spine_live = false;
    if let Some((pos, size, rot, vis)) = c.get_game_object("serpent_spine").map(|o| (o.position, o.size, o.rotation, o.visible)) {
        if vis {
            // Thin while it winds up (the warning), full while it hurts.
            let live = size.1 >= SERPENT_LASH_THICKNESS * 0.8;
            if let Some(o) = c.get_game_object_mut("serpent_spine") {
                o.clear_glow();
                o.set_image(Image { recolor: None, shape: ShapeType::Rectangle(0.0, size, 0.0), image: ribbon_img(),
                    color: Some(Color(255, 255, 255, if live { 255 } else { 150 })) });
            }
            let mid = (pos.0 + size.0 * 0.5, pos.1 + size.1 * 0.5);
            let d = (rot.to_radians().cos(), rot.to_radians().sin());
            spine = Some((mid, size, rot));
            spine_live = live && !frozen;
            if live && !frozen {
                if f.t % 30 == 0 { k::trace("serpent spine live"); }
                if f.t % 2 == 0 {
                    f.ghosts.emit(P::at(mid.0, mid.1).life(16.0).size(size.0, size.1).rot(rot, 0.0)
                        .shape(k::EXTRA).rgb([200, 150, 255], [60, 20, 140]).alpha(0.45).fade_in(0.01));
                }
            }
            if live && !frozen && !on_gpu {
                // Glints crackling along it, sparks shed off the far end.
                for _ in 0..2 {
                    let u = k::rnds(rng) * 0.5;
                    let (x, y) = (mid.0 + d.0 * size.0 * u, mid.1 + d.1 * size.0 * u);
                    let s = 70.0 + 90.0 * k::rnd(rng);
                    f.sparks.emit(P::at(x, y).life(10.0 + 8.0 * k::rnd(rng)).size(s, s).rot(k::rnd(rng) * 90.0, 0.0)
                        .shape(k::STAR).rgb([245, 225, 255], [150, 80, 255]).fade_in(0.01));
                }
                let n = (-d.1, d.0);
                for end in [-0.5f32, 0.5] {
                    let (x, y) = (mid.0 + d.0 * size.0 * end, mid.1 + d.1 * size.0 * end);
                    let side = if k::rnd(rng) < 0.5 { 1.0 } else { -1.0 };
                    let sp = 14.0 + 16.0 * k::rnd(rng);
                    let (vx, vy) = (n.0 * side * sp + k::rnds(rng) * 6.0, n.1 * side * sp + k::rnds(rng) * 6.0);
                    f.sparks.emit(P::at(x, y).vel(vx, vy).life(16.0 + 10.0 * k::rnd(rng)).size(140.0, 14.0)
                        .drag(0.92).shape(k::SPARK).align().rgb([235, 210, 255], [110, 40, 230]));
                }
            }
        }
    }

    if on_gpu { f.gpu.spine(c, spine, spine_live); }

    // ── The rifts: a turning rim, motes spiralling in ──
    for (i, (rift_name, [rim, outer_rim])) in RIFT_NAMES.iter().zip(RIM_NAMES).enumerate() {
        let rift = c.get_game_object(rift_name).filter(|o| o.visible)
            .map(|o| (o.position.0 + o.size.0 * 0.5, o.position.1 + o.size.1 * 0.5, o.size.0 * 0.5));
        if on_gpu {
            let held = rift.filter(|_| !frozen).map(|(x, y, r)| ((x, y), r));
            f.gpu.motes[i].follow(c, held);
        }
        let Some((x, y, r)) = rift else {
            k::hide(c, rim);
            k::hide(c, outer_rim);
            continue;
        };
        if f.t % 60 == 0 { k::trace("serpent rift"); }
        let spin = t * 3.0 * if i == 0 { 1.0 } else { -1.0 };
        k::put(c, rim, &rim_img(), (x, y), (r * 2.5, r * 2.5), spin, [255, 255, 255, 230]);
        k::put(c, outer_rim, &rim_img(), (x, y), (r * 3.2, r * 3.2), -spin * 0.6 + 40.0, [190, 150, 255, 140]);
        if !frozen && !on_gpu && f.t % 2 == 0 {
            let a = k::rnd(rng) * tau;
            let rr = r * (1.8 + 0.8 * k::rnd(rng));
            let (px, py) = (x + a.cos() * rr, y + a.sin() * rr);
            // Inward and round: a short streak tangent to the swirl.
            let sw = if i == 0 { 1.0 } else { -1.0 };
            let (vx, vy) = (-a.cos() * 22.0 - a.sin() * 22.0 * sw, -a.sin() * 22.0 + a.cos() * 22.0 * sw);
            f.sparks.emit(P::at(px, py).vel(vx, vy).life(rr / 32.0).size(150.0, 12.0).shape(k::SPARK).align()
                .rgb([200, 180, 255], [255, 255, 255]).alpha(0.9));
        }
    }

    // ── An eruption: the head bursting out of the rift ahead ──
    if !frozen {
        if phase == RiftPhase::Emerge && f.last_phase != Some(RiftPhase::Emerge) {
            match next.or(hole) {
                Some(at) if on_gpu => f.gpu.erupt(c, at),
                Some(at) => erupt(f, at, rng),
                None => {}
            }
        }
        f.last_phase = Some(phase);
    }

    // ── The launched tail: a violet plasma trail ──
    if on_gpu { f.gpu.tail(c, (tail_out && !frozen).then_some(tail_pos)); }
    if tail_out && !frozen && !on_gpu {
        if f.t % 20 == 0 { k::trace("serpent tail out"); }
        for _ in 0..2 {
            let s = 60.0 + 70.0 * k::rnd(rng);
            f.sparks.emit(P::at(tail_pos.0 + k::rnds(rng) * 40.0, tail_pos.1 + k::rnds(rng) * 40.0)
                .vel(k::rnds(rng) * 2.0, k::rnds(rng) * 2.0).life(26.0 + 10.0 * k::rnd(rng)).size(s, s).grow(-0.5)
                .shape(k::DOT).rgb([220, 190, 255], [80, 20, 180]).fade_in(0.01));
        }
    }

    if !frozen { f.ghosts.step(); f.sparks.step(); }
    f.rng = *rng;
    f.ghosts.draw(c); f.sparks.draw(c);
}
