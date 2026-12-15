//! GPU twins of the bosses' CPU particle pools (render audit G9).
//!
//! An `fx_kit::Pool` particle is a game object: a draw item and a physics body, its picture set
//! every tick. A `Spray` is one engine emitter (`Canvas::play_particles`): the GPU places every
//! particle from its age, so nothing is simulated, set or uploaded per particle.
//!
//! Emitters hang off an `Anchor`, an imageless object on the pool's layer, so they are drawn at
//! that layer's depth as the pool's quads were. Every spray trails (`ParticleMotion::follow` 0):
//! a particle stays where its emitter was at its birth, as a pool's did, along the path the
//! anchor took (engine E6, synful_quartz `1ba5445`).
//!
//! Terms are the pools' own, per 60 Hz tick (`TICKS_PER_SECOND`), converted once at play.

use std::sync::OnceLock;

use quartz::gpu_particles::{EmitArea, Emission, ParticleEmitter, ParticleLook, ParticleMotion, ParticleShape};
use quartz::{CollisionMode, GameObject, Target};

use super::fx_kit::{self as kit, Img};
use crate::constants::TICKS_PER_SECOND;
use crate::graphics::Quality;
use crate::look_options::LookOptions;

/// An imageless object that emitters hang off: their place, and their depth in the draw.
pub struct Anchor {
    pub name: String,
    pub layer: i32,
    is_made: bool,
}

impl Anchor {
    pub fn new(name: impl Into<String>, layer: i32) -> Self {
        Self { name: name.into(), layer, is_made: false }
    }

    /// Centre the anchor on `at`, its box `reach` across: as wide as what it draws, so the
    /// anchor is not culled while any of its particles can be in view.
    pub fn place(&mut self, canvas: &mut quartz::Canvas, at: (f32, f32), reach: f32) {
        if !self.is_made {
            self.is_made = true;
            if canvas.get_game_object(&self.name).is_none() {
                canvas.add_game_object(self.name.clone(), self.build());
            }
        }
        if let Some(anchor) = canvas.get_game_object_mut(&self.name) {
            anchor.visible = true;
            anchor.size = (reach, reach);
            anchor.position = (at.0 - reach * 0.5, at.1 - reach * 0.5);
            anchor.momentum = (0.0, 0.0);
        }
    }

    /// Turn the anchor to `degrees`: a `Line` or `Box` area is laid along it as drawn, so
    /// particles released along a turning bar stay on the bar.
    pub fn turn(&self, canvas: &mut quartz::Canvas, degrees: f32) {
        if let Some(anchor) = canvas.get_game_object_mut(&self.name) {
            anchor.rotation = degrees;
        }
    }

    pub fn hide(&self, canvas: &mut quartz::Canvas) {
        if let Some(anchor) = canvas.get_game_object_mut(&self.name) {
            anchor.visible = false;
        }
    }

    fn build(&self) -> GameObject {
        let mut anchor = GameObject::build(&self.name).position(-9000.0, -9000.0).size(8.0, 8.0).layer(self.layer).finish();
        anchor.visible = false;
        anchor.gravity = 0.0;
        anchor.unlit = true;
        anchor.collision_mode = CollisionMode::NonPlatform;
        anchor
    }
}

/// One emitter authored in a pool's terms: a shape from `fx_kit`, speeds in pixels a tick,
/// lives in ticks, drag as the share of speed kept each tick.
#[derive(Clone)]
pub struct Spray {
    emitter: ParticleEmitter,
    image: Img,
    behind: f32,
}

impl Spray {
    /// One `fx_kit` shape, released once from a point, in still air.
    pub fn new(shape: usize) -> Self {
        Self::with_image(kit::img(shape))
    }

    /// A picture of the boss's own (white-based, tinted like the shapes).
    pub fn with_image(image: Img) -> Self {
        let emitter = ParticleEmitter {
            emission: Emission::Burst { count: 1, every: None },
            area: EmitArea::Point,
            lifetime: (0.5, 0.5),
            motion: ParticleMotion { speed: (0.0, 0.0), direction: 0.0, spread: 0.0, gravity: (0.0, 0.0), drag: 0.0, spin: (0.0, 0.0), follow: 0.0 },
            look: ParticleLook {
                shape: ParticleShape::Texture,
                size: (20.0, 20.0),
                size_jitter: 0.0,
                color: ([1.0; 4], [1.0; 4]),
                fade: (0.08, 0.45),
                additive: 0.0,
                stretch: 0.0,
                keys: [None; 2],
            },
            seed: 1,
        };
        Self { emitter, image, behind: 0.0 }
    }

    /// `per_tick` particles a tick for as long as it plays, thinned on lower settings as
    /// `graphics::keep_particle` thins the pools.
    #[must_use]
    pub fn stream(mut self, per_tick: f32) -> Self {
        self.emitter.emission = Emission::Stream { rate: per_tick * TICKS_PER_SECOND * Self::kept_share(), duration: None };
        self
    }

    /// `count` particles at once (at least one on any setting).
    #[must_use]
    pub fn burst(mut self, count: u32) -> Self {
        let kept = (count as f32 * Self::kept_share()).round().max(1.0);
        self.emitter.emission = Emission::Burst { count: kept as u32, every: None };
        self
    }

    #[must_use]
    pub fn life(mut self, ticks: (f32, f32)) -> Self {
        self.emitter.lifetime = (ticks.0 / TICKS_PER_SECOND, ticks.1 / TICKS_PER_SECOND);
        self
    }

    /// Released anywhere within `radius` of the emitter's point.
    #[must_use]
    pub fn within(mut self, radius: f32) -> Self {
        self.emitter.area = EmitArea::Circle { radius };
        self
    }

    /// Released anywhere within a box `width` x `height` round the emitter's point.
    #[must_use]
    pub fn within_box(mut self, width: f32, height: f32) -> Self {
        self.emitter.area = EmitArea::Box { width, height };
        self
    }

    /// Released anywhere along a bar `length` long, laid along its anchor's turn.
    #[must_use]
    pub fn along(mut self, length: f32) -> Self {
        self.emitter.area = EmitArea::Line { length };
        self
    }

    /// Launched at `speed` pixels a tick, `direction` degrees (0 right, 90 down) give or take
    /// half of `spread`.
    #[must_use]
    pub fn launch(mut self, speed: (f32, f32), direction: f32, spread: f32) -> Self {
        self.emitter.motion.speed = (speed.0 * TICKS_PER_SECOND, speed.1 * TICKS_PER_SECOND);
        self.emitter.motion.direction = direction;
        self.emitter.motion.spread = spread;
        self
    }

    /// The share of speed a particle keeps each tick (`P::drag`), and its pull in pixels a tick
    /// squared (`P::grav`, positive down).
    #[must_use]
    pub fn drag(mut self, kept_per_tick: f32, pull: (f32, f32)) -> Self {
        self.emitter.motion.drag = -kept_per_tick.clamp(1e-4, 1.0).ln() * TICKS_PER_SECOND;
        let squared = TICKS_PER_SECOND * TICKS_PER_SECOND;
        self.emitter.motion.gravity = (pull.0 * squared, pull.1 * squared);
        self
    }

    /// `across` pixels at birth, each particle up to `jitter` larger or smaller, grown by
    /// `grow` (`P::grow`: 1 doubles it) by its death.
    #[must_use]
    pub fn size(mut self, across: f32, jitter: f32, grow: f32) -> Self {
        self.emitter.look.size = (across, across * (1.0 + grow).max(0.0));
        self.emitter.look.size_jitter = jitter;
        self
    }

    /// Drawn `extra` pixels longer along its flight for each pixel a tick it travels.
    #[must_use]
    pub fn stretch(mut self, extra: f32) -> Self {
        self.emitter.look.stretch = extra / TICKS_PER_SECOND;
        self
    }

    /// Tint at birth and death (sRGB, as the pools tint), at `alpha`, faded in over `fade_in`
    /// of its life and out over the last 45% as `Pool::draw` fades.
    #[must_use]
    pub fn tint(mut self, birth: [u8; 3], death: [u8; 3], alpha: f32, fade_in: f32) -> Self {
        let opacity = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        let linear = |rgb: [u8; 3]| ParticleLook::srgb8([rgb[0], rgb[1], rgb[2], opacity]);
        self.emitter.look.color = (linear(birth), linear(death));
        self.emitter.look.fade = (fade_in.max(1e-3), 0.45);
        self
    }

    /// Turning `degrees` a tick either way at random (`P::spin`).
    #[must_use]
    pub fn spin(mut self, degrees: f32) -> Self {
        self.emitter.motion.spin = (-degrees * TICKS_PER_SECOND, degrees * TICKS_PER_SECOND);
        self
    }

    /// Released `behind` pixels back from its anchor along the heading it trails
    /// (`Trails` only).
    #[must_use]
    pub fn behind(mut self, pixels: f32) -> Self {
        self.behind = pixels;
        self
    }

    #[must_use]
    pub fn seed(mut self, seed: u32) -> Self {
        self.emitter.seed = seed;
        self
    }

    /// Play it as `name` on `anchor`, `offset` from its centre; a running emitter of that name
    /// is replaced.
    pub fn play(&self, canvas: &mut quartz::Canvas, name: &str, anchor: &Anchor, offset: (f32, f32)) {
        canvas.play_particles(name, self.emitter, Some(&Target::name(anchor.name.as_str())), offset);
        canvas.set_particles_image(name, self.image.clone());
    }

    /// Whether boss particles run on the GPU this run (`LookOptions::gpu_bursts`).
    pub fn is_on() -> bool {
        LookOptions::current().gpu_bursts
    }

    /// The share of particles `graphics::keep_particle` keeps at the current setting.
    fn kept_share() -> f32 {
        match crate::graphics::quality() {
            Quality::High => 1.0,
            Quality::Medium => 0.7,
            Quality::Low => 0.4,
        }
    }

    /// `fx_kit::FLAME` turned to point along +x, the way a stretched particle faces its flight.
    pub fn flame_along() -> Img {
        static TURNED: OnceLock<Img> = OnceLock::new();
        kit::cached(&TURNED, || image::imageops::rotate90(kit::img(kit::FLAME).as_ref()))
    }

    /// `image` resized to `width` x `height` in the middle of a clear square: a square
    /// particle draws a picture that is not square without squashing it.
    pub fn boxed(image: &image::RgbaImage, width: u32, height: u32) -> image::RgbaImage {
        let side = width.max(height);
        let fitted = image::imageops::resize(image, width.max(1), height.max(1), image::imageops::FilterType::Triangle);
        let mut square = image::RgbaImage::new(side, side);
        image::imageops::overlay(&mut square, &fitted, i64::from((side - width) / 2), i64::from((side - height) / 2));
        square
    }

    /// Release points spaced round a circle: `(offset, outward degrees)` for each of `count`.
    pub fn round(radius: f32, count: usize) -> Vec<((f32, f32), f32)> {
        (0..count)
            .map(|index| {
                let degrees = index as f32 * 360.0 / count as f32;
                let (sin, cos) = degrees.to_radians().sin_cos();
                ((cos * radius, sin * radius), degrees)
            })
            .collect()
    }
}

/// Bursts left where they are released (a slam, a splash, a ring): a few anchors used in turn,
/// each set down at its burst and holding that burst's emitters until the slot comes round.
pub struct Bursts {
    slots: Vec<BurstSlot>,
    next: usize,
}

struct BurstSlot {
    anchor: Anchor,
    names: Vec<String>,
}

impl Bursts {
    /// Bursts alive at once; the seventh replaces the first, long gone at the bosses' pace.
    const SLOTS: usize = 6;

    pub fn new(prefix: &str, layer: i32) -> Self {
        let slots = (0..Self::SLOTS)
            .map(|slot| BurstSlot { anchor: Anchor::new(format!("{prefix}_at_{slot}"), layer), names: Vec::new() })
            .collect();
        Self { slots, next: 0 }
    }

    /// Release `sprays` together at `at`; `reach` is how far across they spread.
    pub fn fire(&mut self, canvas: &mut quartz::Canvas, at: (f32, f32), reach: f32, sprays: &[Spray]) {
        let Some(slot) = self.slots.get_mut(self.next) else { return };
        self.next = (self.next + 1) % Self::SLOTS;
        slot.anchor.place(canvas, at, reach);
        while slot.names.len() < sprays.len() {
            slot.names.push(format!("{}_{}", slot.anchor.name, slot.names.len()));
        }
        for (spray, name) in sprays.iter().zip(&slot.names) {
            spray.play(canvas, name, &slot.anchor, (0.0, 0.0));
        }
    }

    pub fn clear(&mut self, canvas: &mut quartz::Canvas) {
        for slot in &self.slots {
            slot.names.iter().for_each(|name| canvas.remove_particles(name));
            slot.anchor.hide(canvas);
        }
    }
}

/// One object a `Trails` follows this tick: its key (a pool index), centre and heading in
/// degrees (0 right, 90 down).
#[derive(Clone, Copy)]
pub struct Trailed {
    pub key: usize,
    pub at: (f32, f32),
    pub heading: f32,
}

/// Sprays trailing moving objects (bolts, shards). Each object in flight holds a slot whose
/// anchors follow it, one per spray, so each spray keeps its pool's layer; a spray's launch
/// direction is taken from the heading (0 = straight ahead, 180 = back). When the object goes,
/// its slot stops releasing and stays where it was until the last particle has died, then
/// serves the next object, so a pool index reused at once never cuts a trail short.
pub struct Trails {
    prefix: String,
    sprays: Vec<(Spray, i32)>,
    slots: Vec<TrailSlot>,
    reach: f32,
    linger_ticks: u32,
    /// Whether a turn of the heading turns any spray's launch; a spray thrown every way
    /// (spread 360) looks the same at any heading, so its emitter is never looked up to turn.
    turns: bool,
}

struct TrailSlot {
    anchors: Vec<Anchor>,
    /// Its emitters' names, one per spray (`<anchor>_fx`).
    emitters: Vec<String>,
    key: Option<usize>,
    heading: f32,
    linger: u32,
    seed: u32,
}

impl Trails {
    /// `sprays` with the layer each draws on; `reach` covers one trail end to end.
    pub fn new(prefix: &str, sprays: Vec<(Spray, i32)>, reach: f32) -> Self {
        let longest = sprays.iter().map(|(spray, _)| spray.emitter.lifetime.1).fold(0.0, f32::max);
        let linger_ticks = (longest * TICKS_PER_SECOND).ceil() as u32 + 2;
        let turns = sprays.iter().any(|(spray, _)| spray.emitter.motion.spread < 360.0);
        Self { prefix: prefix.to_owned(), sprays, slots: Vec::new(), reach, linger_ticks, turns }
    }

    /// Follow the objects in flight this tick; any object not listed has gone.
    pub fn track(&mut self, canvas: &mut quartz::Canvas, live: &[Trailed]) {
        for slot in &mut self.slots {
            slot.release_if_gone(canvas, live, self.linger_ticks);
        }
        for object in live {
            let index = self.slot_for(object.key);
            self.follow(canvas, index, object);
        }
    }

    pub fn clear(&mut self, canvas: &mut quartz::Canvas) {
        for slot in &mut self.slots {
            slot.key = None;
            slot.linger = 0;
            slot.emitters.iter().for_each(|name| canvas.remove_particles(name));
            slot.anchors.iter().for_each(|anchor| anchor.hide(canvas));
        }
    }

    /// The slot following `key`, else a free one (made if every slot is busy).
    fn slot_for(&mut self, key: usize) -> usize {
        if let Some(index) = self.slots.iter().position(|slot| slot.key == Some(key)) {
            return index;
        }
        if let Some(index) = self.slots.iter().position(|slot| slot.key.is_none() && slot.linger == 0) {
            return index;
        }
        let index = self.slots.len();
        let anchors: Vec<Anchor> = self.sprays.iter().enumerate()
            .map(|(spray, (_, layer))| Anchor::new(format!("{}_{index}_{spray}", self.prefix), *layer))
            .collect();
        let emitters = anchors.iter().map(|anchor| format!("{}_fx", anchor.name)).collect();
        self.slots.push(TrailSlot { anchors, emitters, key: None, heading: 0.0, linger: 0, seed: 0x7A00 + 16 * index as u32 });
        index
    }

    fn follow(&mut self, canvas: &mut quartz::Canvas, index: usize, object: &Trailed) {
        let Some(slot) = self.slots.get_mut(index) else { return };
        let (sin, cos) = object.heading.to_radians().sin_cos();
        for ((spray, _), anchor) in self.sprays.iter().zip(&mut slot.anchors) {
            let at = (object.at.0 - cos * spray.behind, object.at.1 - sin * spray.behind);
            anchor.place(canvas, at, self.reach);
        }
        if slot.key != Some(object.key) {
            slot.key = Some(object.key);
            slot.linger = 0;
            slot.heading = object.heading;
            slot.seed = slot.seed.wrapping_add(1);
            let pairs = slot.anchors.iter().zip(&slot.emitters);
            for (spray_index, ((spray, _), (anchor, name))) in self.sprays.iter().zip(pairs).enumerate() {
                let mut turned = spray.clone().seed(slot.seed.wrapping_mul(31).wrapping_add(spray_index as u32));
                turned.emitter.motion.direction += object.heading;
                turned.play(canvas, name, anchor, (0.0, 0.0));
            }
        } else if self.turns && (object.heading - slot.heading).abs() > 1.0 {
            let turn = object.heading - slot.heading;
            slot.heading = object.heading;
            for name in &slot.emitters {
                if let Some(effect) = canvas.particles_mut(name) {
                    effect.emitter.motion.direction += turn;
                }
            }
        }
    }
}

impl TrailSlot {
    /// Its object has gone: stop releasing, and once the last particle has died, hide.
    fn release_if_gone(&mut self, canvas: &mut quartz::Canvas, live: &[Trailed], linger_ticks: u32) {
        if let Some(key) = self.key {
            if live.iter().any(|object| object.key == key) {
                return;
            }
            self.key = None;
            self.linger = linger_ticks;
            self.emitters.iter().for_each(|name| canvas.stop_particles(name));
            return;
        }
        if self.linger > 0 {
            self.linger -= 1;
            if self.linger == 0 {
                self.anchors.iter().for_each(|anchor| anchor.hide(canvas));
            }
        }
    }
}
