use std::sync::{Arc, OnceLock, Mutex};
use std::collections::HashMap;
use crate::constants::*;
use quartz::AnimatedSprite;

// ─────────────────────────────────────────────────────────────────────────────
// Primitives
// ─────────────────────────────────────────────────────────────────────────────

/// Generate a gravity well image with concentric stepped-alpha rings.
/// `visual_r` is the visual radius in pixels. The returned image is (2*visual_r) square.
/// Rings fade from high alpha in the center to low alpha at the edge.
/// Largest edge any generated sprite is rasterised at.
///
/// Nothing here is a photograph: these are soft radial patterns stretched to an
/// object's WORLD size, so texel density well below 1:1 is invisible. Sizing
/// them from a world radius instead meant the Colossus's 2600-unit clap ring
/// rasterised a 5200x5200 buffer — 27 million pixels through a per-pixel loop,
/// 108 MB of RGBA — during scene construction. That is a visible stall on a
/// phone, and on top of it the GPU could not hold the result: phones commonly
/// cap `max_texture_dimension_2d` at 4096, where desktops allow 8192+.
///
/// 2048 is comfortably under every device limit and still finer than these
/// patterns can show.
pub const MAX_GENERATED_TEX: u32 = 2048;

pub fn gwell_ring_img(visual_r: f32, r: u8, g: u8, b: u8, ring_count: u32, base_alpha: f32) -> image::RgbaImage {
    // Rasterise at a capped resolution and scale the PATTERN to match, so a
    // large ring is drawn softer rather than bigger. `visual_r` keeps meaning
    // "radius in world units"; only the pixel budget is bounded.
    let full = (visual_r * 2.0).ceil().max(2.0) as u32;
    let d = full.min(MAX_GENERATED_TEX);
    let px_per_unit = d as f32 / full as f32;
    let visual_r = visual_r * px_per_unit;
    let mut img = image::RgbaImage::new(d, d);
    let ctr = visual_r;
    let rings = ring_count.max(1);

    for py in 0..d {
        for px in 0..d {
            let dx = px as f32 + 0.5 - ctr;
            let dy = py as f32 + 0.5 - ctr;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > visual_r { continue; }

            // Which ring band does this pixel fall in? (0 = innermost)
            let norm = dist / visual_r; // 0..1
            let band = (norm * rings as f32).floor().min(rings as f32 - 1.0) as u32;

            // Alpha steps down from center outward
            let step_alpha = 1.0 - (band as f32 / rings as f32);
            let alpha = (base_alpha * step_alpha).clamp(0.0, 255.0) as u8;

            // Slight brightness boost toward center
            let bright = 1.0 + 0.3 * (1.0 - norm);
            let pr = (r as f32 * bright).min(255.0) as u8;
            let pg = (g as f32 * bright).min(255.0) as u8;
            let pb = (b as f32 * bright).min(255.0) as u8;

            img.put_pixel(px, py, image::Rgba([pr, pg, pb, alpha]));
        }
    }
    img
}

/// Cached version of `gwell_ring_img`. Returns an `Arc<RgbaImage>` that is
/// shared across all callers with the same parameters. The cache key encodes
/// `(visual_r, r, g, b, ring_count, base_alpha)` so each unique combo is
/// rasterized exactly once.
pub fn gwell_ring_cached(visual_r: f32, r: u8, g: u8, b: u8, ring_count: u32, base_alpha: f32) -> Arc<image::RgbaImage> {
    static CACHE: OnceLock<Mutex<HashMap<(u32, u8, u8, u8, u32, u32), Arc<image::RgbaImage>>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (visual_r.to_bits(), r, g, b, ring_count, base_alpha.to_bits());
    let mut guard = map.lock().unwrap();
    if let Some(cached) = guard.get(&key) {
        return cached.clone();
    }
    let img: Arc<image::RgbaImage> = gwell_ring_img(visual_r, r, g, b, ring_count, base_alpha).into();
    guard.insert(key, img.clone());
    img
}

/// Flip an RgbaImage vertically (mirror top-to-bottom).
pub fn flip_image_vertical(src: &image::RgbaImage) -> image::RgbaImage {
    let (w, h) = (src.width(), src.height());
    let mut out = image::RgbaImage::new(w, h);
    for py in 0..h {
        for px in 0..w {
            out.put_pixel(px, py, *src.get_pixel(px, h - 1 - py));
        }
    }
    out
}

/// Composite a starfield (quartz Image) into the upper half of a gradient.
/// The starfield occupies `0..split_y` and the gradient fills `split_y..h`.
/// A soft blend zone of `blend_h` pixels smooths the transition.
pub fn composite_starfield_gradient(
    starfield: &image::RgbaImage,
    gradient: &image::RgbaImage,
    out_w: u32,
    out_h: u32,
    blend_h: u32,
) -> image::RgbaImage {
    composite_starfield_gradient_with_ratio(starfield, gradient, out_w, out_h, blend_h, 0.56)
}

pub fn composite_starfield_gradient_with_ratio(
    starfield: &image::RgbaImage,
    gradient: &image::RgbaImage,
    out_w: u32,
    out_h: u32,
    blend_h: u32,
    split_ratio: f32,
) -> image::RgbaImage {
    let split = StarSplit::new(out_h, blend_h, split_ratio);
    image::RgbaImage::from_fn(out_w, out_h, |px, py| {
        let star_px = *starfield.get_pixel(px % starfield.width(), py % starfield.height());
        let grad_px = *gradient.get_pixel(px % gradient.width(), py % gradient.height());
        split.over(star_px, grad_px, py)
    })
}

/// Where a sky's starfield gives way to its gradient: pure stars above, a soft blend over
/// `2 * blend_h` rows, the gradient below. Row-local, so a sky can be written in bands of rows.
#[derive(Clone, Copy)]
pub struct StarSplit {
    split_y: u32,
    blend_h: u32,
}

impl StarSplit {
    /// The split for a sky `out_h` tall; `split_ratio` moves it down so the stars fill more.
    pub fn new(out_h: u32, blend_h: u32, split_ratio: f32) -> Self {
        Self { split_y: ((out_h as f32) * split_ratio.clamp(0.35, 0.90)) as u32, blend_h }
    }

    /// The run's sky split (`composite_starfield_gradient`).
    pub fn of(out_h: u32) -> Self {
        Self::new(out_h, out_h / 8, 0.56)
    }

    /// The sky pixel in row `py` from its star and gradient pixels.
    pub fn over(self, star_px: image::Rgba<u8>, grad_px: image::Rgba<u8>, py: u32) -> image::Rgba<u8> {
        let blend_start = self.split_y.saturating_sub(self.blend_h);
        if py < blend_start {
            return star_px;
        }
        if py >= self.split_y + self.blend_h {
            return grad_px;
        }
        let blend_end = (self.split_y + self.blend_h) as f32;
        let t = ((py as f32 - blend_start as f32) / (blend_end - blend_start as f32)).clamp(0.0, 1.0);
        let mix = |channel: usize| (f32::from(star_px[channel]) * (1.0 - t) + f32::from(grad_px[channel]) * t) as u8;
        image::Rgba([mix(0), mix(1), mix(2), 255])
    }
}

/// The sky's stars: placed and lit as `quartz::star_field` places them over the whole VW x VH
/// screen, drawn into a smaller picture. Each star keeps its brightness (a picture pixel takes
/// the brightest screen pixel it covers), where a filtered shrink would dim the one-pixel stars.
pub struct SkyStars;

impl SkyStars {
    const SEED: u64 = 0xCAFE_BABE;
    /// The moving star layer's own stars. Made from the sky's own field it drew every star a
    /// second time, a short way off the first and always offset the same way, so the stars came
    /// in lined-up twins as the layer drifted over the sky.
    const OVERLAY_SEED: u64 = 0x5EED_57A2;

    /// The starfield `width` x `height` pixels big.
    pub fn field(size: (u32, u32)) -> image::RgbaImage {
        Self::seeded(size, Self::SEED)
    }

    /// The moving star layer's starfield: as many stars, as bright, in other places.
    pub fn overlay_field(size: (u32, u32)) -> image::RgbaImage {
        Self::seeded(size, Self::OVERLAY_SEED)
    }

    fn seeded((width, height): (u32, u32), seed: u64) -> image::RgbaImage {
        let (screen_w, screen_h) = (VW as u32, VH as u32);
        let mut img = image::RgbaImage::from_pixel(width, height, image::Rgba([5, 5, 15, 255]));
        let mut state = seed;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..STARFIELD_STAR_COUNT {
            let x = (next() % u64::from(screen_w)) as i32;
            let y = (next() % u64::from(screen_h)) as i32;
            let brightness = 100 + (next() % 156) as u8;
            let size_roll = next() % 100;
            let radius: i32 = if size_roll < 70 { 0 } else if size_roll < 92 { 1 } else { 2 };
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    let (sx, sy) = (x + dx, y + dy);
                    let dist = ((dx * dx + dy * dy) as f32).sqrt();
                    if sx < 0 || sy < 0 || sx >= screen_w as i32 || sy >= screen_h as i32 || dist > radius as f32 + 0.5 {
                        continue;
                    }
                    let lit = (f32::from(brightness) * (1.0 - dist / (radius as f32 + 1.0))).min(255.0) as u8;
                    let at = img.get_pixel_mut(sx as u32 * width / screen_w, sy as u32 * height / screen_h);
                    for (channel, value) in [lit, lit, lit.saturating_add(20)].into_iter().enumerate() {
                        at[channel] = at[channel].max(value);
                    }
                }
            }
        }
        img
    }
}

/// Texels per world unit in the boss arenas' generated pictures (danger zones, gravity wells):
/// the boss camera's zoom, so one texel is about one pixel of a 4K screen. A texel per world unit
/// held 41 MB for the Colossus's four danger zones alone.
pub const ARENA_TEXELS_PER_UNIT: f32 = BOSS_CAM_ZOOM;

/// A boss arena's generated picture, sized by `ARENA_TEXELS_PER_UNIT`.
pub struct ArenaPicture;

impl ArenaPicture {
    /// The side in texels of a round picture `radius` world units across its half.
    pub fn side(radius: u32) -> u32 {
        ((radius * 2) as f32 * ARENA_TEXELS_PER_UNIT).round().max(2.0) as u32
    }
}

pub fn solid(r: u8, g: u8, b: u8, a: u8) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(1, 1);
    img.put_pixel(0, 0, image::Rgba([r, g, b, a]));
    img
}

/// Turret composite image: circle body at center with a rectangular barrel
/// extending to the right.  The object is square so the rotation pivot is
/// the body's centre.

/// Translucent danger zone: a soft filled disc (alpha ~64) with a bright ring
/// (alpha 255) so it reads as "this area will be hit" during a boss telegraph.
/// `radius` is in pixels (the full diameter is 2×radius).
pub fn danger_zone(radius: u32, r: u8, g: u8, b: u8) -> image::RgbaImage {
    let d = ArenaPicture::side(radius);
    let mut img = image::RgbaImage::new(d, d);
    let c = d as f32 * 0.5;
    let ring_w = 6.0 * ARENA_TEXELS_PER_UNIT;
    for py in 0..d {
        for px in 0..d {
            let dx = px as f32 - c + 0.5;
            let dy = py as f32 - c + 0.5;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= c {
                let a = if dist >= c - ring_w { 255 } else { 64 };
                img.put_pixel(px, py, image::Rgba([r, g, b, a]));
            }
        }
    }
    img
}

// ── Composite body-part silhouette helpers ────────────────────────────────────
// The Colossus parts are assembled out of primitives (circles + rounded rects)
// into one rasterised silhouette, so a hand reads as a hand, a torso as a torso
// and a head as a head — not a slightly-large circle. Built once at bootstrap.

/// Fill a disc of radius `r` centred at `(cx, cy)`.
pub fn fill_circle(img: &mut image::RgbaImage, cx: f32, cy: f32, r: f32, c: [u8; 4]) {
    let (w, h) = img.dimensions();
    let x0 = ((cx - r).max(0.0)) as i32;
    let x1 = ((cx + r).min(w as f32)) as i32;
    let y0 = ((cy - r).max(0.0)) as i32;
    let y1 = ((cy + r).min(h as f32)) as i32;
    for py in y0..y1 {
        for px in x0..x1 {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            if dx * dx + dy * dy <= r * r {
                img.put_pixel(px as u32, py as u32, image::Rgba(c));
            }
        }
    }
}

/// Fill an axis-aligned rounded rectangle (`x..=x+w`, `y..=y+h`, corner radius `r`).
pub fn fill_rounded_rect(
    img: &mut image::RgbaImage,
    x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 4],
) {
    let (iw, ih) = img.dimensions();
    let x1 = x + w;
    let y1 = y + h;
    let rr = r.min(w * 0.5).min(h * 0.5);
    let px0 = x.max(0.0) as i32;
    let px1 = (x1.min(iw as f32)) as i32;
    let py0 = y.max(0.0) as i32;
    let py1 = (y1.min(ih as f32)) as i32;
    for py in py0..py1 {
        for px in px0..px1 {
            let cx = px as f32 + 0.5;
            let cy = py as f32 + 0.5;
            if cx < x || cx > x1 || cy < y || cy > y1 { continue; }
            let dx = if cx < x + rr { x + rr - cx } else if cx > x1 - rr { cx - (x1 - rr) } else { 0.0 };
            let dy = if cy < y + rr { y + rr - cy } else if cy > y1 - rr { cy - (y1 - rr) } else { 0.0 };
            if dx > 0.0 && dy > 0.0 {
                if dx * dx + dy * dy > rr * rr { continue; }
            }
            img.put_pixel(px as u32, py as u32, image::Rgba(c));
        }
    }
}

/// A large boss hand: a broad palm with four stubby fingers hanging below and a
/// thumb on the side. `size` is the square output edge; `rgb` is the hand color.
pub fn colossus_hand(size: u32, rgb: (u8, u8, u8)) -> image::RgbaImage {
    let s = size as f32;
    let mut img = image::RgbaImage::new(size.max(2), size.max(2));
    let c = [rgb.0, rgb.1, rgb.2, 255];
    let dark = [rgb.0.saturating_sub(30), rgb.1.saturating_sub(30), rgb.2.saturating_sub(30), 255];
    // Palm: wide rounded blob in the upper-middle.
    let palm_w = s * 0.58;
    let palm_h = s * 0.42;
    let palm_x = (s - palm_w) * 0.5;
    let palm_y = s * 0.14;
    fill_rounded_rect(&mut img, palm_x, palm_y, palm_w, palm_h, s * 0.20, c);
    // Four fingers hanging from the palm.
    let finger_w = s * 0.10;
    let finger_h = s * 0.34;
    let gap = (palm_w - finger_w * 4.0) / 5.0;
    for f in 0..4 {
        let fx = palm_x + gap + (f as f32) * (finger_w + gap);
        let fy = palm_y + palm_h - s * 0.06;
        fill_rounded_rect(&mut img, fx, fy, finger_w, finger_h, finger_w * 0.5, dark);
    }
    // Thumb on the inner side.
    fill_rounded_rect(&mut img, palm_x - s * 0.10, palm_y + s * 0.16, s * 0.14, s * 0.26, s * 0.07, dark);
    img
}

/// A large boss torso: broad shoulders, a chest, a narrower waist and a glowing
/// core. `size` is the square output edge; `rgb` is the torso color.
pub fn colossus_torso(size: u32, rgb: (u8, u8, u8)) -> image::RgbaImage {
    let s = size as f32;
    let mut img = image::RgbaImage::new(size.max(2), size.max(2));
    let c = [rgb.0, rgb.1, rgb.2, 255];
    let dark = [rgb.0.saturating_sub(30), rgb.1.saturating_sub(30), rgb.2.saturating_sub(30), 255];
    let cx = s * 0.5;
    // Shoulders: two circles.
    fill_circle(&mut img, cx - s * 0.24, s * 0.30, s * 0.17, dark);
    fill_circle(&mut img, cx + s * 0.24, s * 0.30, s * 0.17, dark);
    // Chest: wide rounded rectangle.
    fill_rounded_rect(&mut img, s * 0.18, s * 0.20, s * 0.64, s * 0.40, s * 0.14, c);
    // Waist: narrower, lower.
    fill_rounded_rect(&mut img, s * 0.30, s * 0.54, s * 0.40, s * 0.26, s * 0.12, dark);
    // Glowing core.
    fill_circle(&mut img, cx, s * 0.40, s * 0.13, [255, 220, 120, 255]);
    img
}

/// A large boss head: a skull with a jaw, a crest and two glowing eyes.
/// `size` is the square output edge; `rgb` is the head color.
pub fn colossus_head(size: u32, rgb: (u8, u8, u8)) -> image::RgbaImage {
    let s = size as f32;
    let mut img = image::RgbaImage::new(size.max(2), size.max(2));
    let c = [rgb.0, rgb.1, rgb.2, 255];
    let dark = [rgb.0.saturating_sub(26), rgb.1.saturating_sub(26), rgb.2.saturating_sub(26), 255];
    let cx = s * 0.5;
    // Skull dome.
    fill_circle(&mut img, cx, s * 0.44, s * 0.30, c);
    // Jaw: a rounded rectangle / circle below the skull.
    fill_rounded_rect(&mut img, cx - s * 0.20, s * 0.58, s * 0.40, s * 0.20, s * 0.10, dark);
    // Crest horns on the sides of the skull.
    fill_rounded_rect(&mut img, cx - s * 0.40, s * 0.22, s * 0.10, s * 0.22, s * 0.05, dark);
    fill_rounded_rect(&mut img, cx + s * 0.30, s * 0.22, s * 0.10, s * 0.22, s * 0.05, dark);
    // Glowing eyes.
    fill_circle(&mut img, cx - s * 0.13, s * 0.42, s * 0.045, [255, 250, 120, 255]);
    fill_circle(&mut img, cx + s * 0.13, s * 0.42, s * 0.045, [255, 250, 120, 255]);
    img
}

/// The Conductor's core: a metronome case — a tapered body with a lit scale
/// slot up its face, drawn so the swinging bob reads against it.
///
/// The bob is a SEPARATE object positioned along an arc each frame rather than
/// part of this image. Baking it in would mean a new image per beat position,
/// and an image rebuilt per frame is a texture upload per frame — the failure
/// mode that cost this project three separate stalls.
pub fn conductor_core(size: u32, rgb: (u8, u8, u8)) -> image::RgbaImage {
    let s = size as f32;
    let mut img = image::RgbaImage::new(size.max(2), size.max(2));
    let c = [rgb.0, rgb.1, rgb.2, 255];
    let dark = [rgb.0.saturating_sub(34), rgb.1.saturating_sub(34), rgb.2.saturating_sub(34), 255];
    let cx = s * 0.5;

    // Tapered case: stacked rows narrowing toward the top give the metronome
    // its wedge without needing a polygon fill.
    let top_y = s * 0.16;
    let bot_y = s * 0.92;
    let half_top = s * 0.13;
    let half_bot = s * 0.34;
    for py in (top_y as u32)..(bot_y as u32).min(size) {
        let t = (py as f32 - top_y) / (bot_y - top_y).max(1.0);
        let half = half_top + (half_bot - half_top) * t;
        let x0 = (cx - half).max(0.0) as u32;
        let x1 = (cx + half).min(s - 1.0) as u32;
        for px in x0..=x1 {
            img.put_pixel(px, py, image::Rgba(c));
        }
    }
    // Base plinth.
    fill_rounded_rect(&mut img, cx - s * 0.38, s * 0.88, s * 0.76, s * 0.10, s * 0.03, dark);
    // Scale slot the bob travels against — dark, so a bright bob reads on it.
    fill_rounded_rect(&mut img, cx - s * 0.035, s * 0.22, s * 0.07, s * 0.60, s * 0.03,
                      [14, 18, 30, 255]);
    // Tick marks down the slot: the scale is what makes the swing legible as a
    // POSITION and not just motion.
    for i in 0..5 {
        let y = s * 0.28 + i as f32 * s * 0.11;
        fill_rounded_rect(&mut img, cx - s * 0.10, y, s * 0.05, s * 0.012, s * 0.006, dark);
        fill_rounded_rect(&mut img, cx + s * 0.05, y, s * 0.05, s * 0.012, s * 0.006, dark);
    }
    img
}

/// A tuning-fork spar: two tines on a stem. Six of these ring the core and
/// flash on the beat, which is one of the fight's two visual beat channels.
pub fn conductor_spar(size: u32, rgb: (u8, u8, u8)) -> image::RgbaImage {
    let s = size as f32;
    let mut img = image::RgbaImage::new(size.max(2), size.max(2));
    let c = [rgb.0, rgb.1, rgb.2, 255];
    let cx = s * 0.5;
    // Two tines.
    fill_rounded_rect(&mut img, cx - s * 0.26, s * 0.06, s * 0.14, s * 0.52, s * 0.07, c);
    fill_rounded_rect(&mut img, cx + s * 0.12, s * 0.06, s * 0.14, s * 0.52, s * 0.07, c);
    // Yoke joining them, and the stem.
    fill_rounded_rect(&mut img, cx - s * 0.26, s * 0.52, s * 0.52, s * 0.14, s * 0.07, c);
    fill_rounded_rect(&mut img, cx - s * 0.07, s * 0.62, s * 0.14, s * 0.32, s * 0.07, c);
    img
}

/// The beat ring: a hollow annulus that expands out of the core on every
/// downbeat. A tell only — it never damages, so it can be read without fear.
pub fn conductor_beat_ring(radius: u32, rgb: (u8, u8, u8), alpha: u8) -> image::RgbaImage {
    let d = (radius * 2).max(2);
    let mut img = image::RgbaImage::new(d, d);
    let c = radius as f32;
    // Thickness scales with radius so the ring stays visible as it grows
    // instead of thinning to nothing at the edge of the arena.
    let thick = (c * 0.06).max(3.0);
    for py in 0..d {
        for px in 0..d {
            let dx = px as f32 - c + 0.5;
            let dy = py as f32 - c + 0.5;
            let dist = (dx * dx + dy * dy).sqrt();
            if (dist - (c - thick)).abs() <= thick {
                // Soften the edges so the ring does not alias into a polygon.
                let edge = 1.0 - ((dist - (c - thick)).abs() / thick).min(1.0);
                let a = (alpha as f32 * edge) as u8;
                img.put_pixel(px, py, image::Rgba([rgb.0, rgb.1, rgb.2, a]));
            }
        }
    }
    img
}

/// The Conductor's weakpoint marker: a bright target ring drawn at exactly the
/// radius a hit lands in, so the circle the player sees is the circle that
/// works. Concentric rings plus crosshair ticks, to read as "strike here"
/// rather than as another glow.
pub fn conductor_weakpoint(radius: u32, rgb: (u8, u8, u8)) -> image::RgbaImage {
    let d = (radius * 2).max(2);
    let mut img = image::RgbaImage::new(d, d);
    let c = radius as f32;
    for py in 0..d {
        for px in 0..d {
            let dx = px as f32 - c + 0.5;
            let dy = py as f32 - c + 0.5;
            let dist = (dx * dx + dy * dy).sqrt() / c; // 0..1
            if dist > 1.0 { continue; }
            // Two rings: the outer edge of the strike zone, and an inner one.
            let outer = 1.0 - ((dist - 0.97).abs() / 0.035).min(1.0);
            let inner = 1.0 - ((dist - 0.55).abs() / 0.030).min(1.0);
            // Crosshair ticks at the cardinals, short so they do not become a
            // cross over the boss art.
            let tick = if (dx.abs() < c * 0.012 || dy.abs() < c * 0.012)
                && dist > 0.80 && dist < 1.0 { 1.0 } else { 0.0 };
            // A faint wash inside, enough to separate the zone from the sky
            // without hiding what is in it.
            let wash = if dist < 0.97 { 0.10 } else { 0.0 };
            let a = ((outer.max(inner).max(tick) * 0.95 + wash) * 255.0).min(255.0) as u8;
            if a > 0 {
                img.put_pixel(px, py, image::Rgba([rgb.0, rgb.1, rgb.2, a]));
            }
        }
    }
    img
}

/// One Resonance pip: a filled or hollow dot. Three of these show the stack
/// count, which was previously tracked only in a variable the player could not
/// see.
pub fn conductor_pip(size: u32, rgb: (u8, u8, u8), filled: bool) -> image::RgbaImage {
    let d = size.max(2);
    let mut img = image::RgbaImage::new(d, d);
    let c = d as f32 * 0.5;
    for py in 0..d {
        for px in 0..d {
            let dx = px as f32 - c + 0.5;
            let dy = py as f32 - c + 0.5;
            let dist = (dx * dx + dy * dy).sqrt() / c;
            if dist > 1.0 { continue; }
            let a = if filled {
                if dist < 0.82 { 255 } else { 90 }
            } else if (dist - 0.85).abs() < 0.14 {
                200
            } else {
                0
            };
            if a > 0 { img.put_pixel(px, py, image::Rgba([rgb.0, rgb.1, rgb.2, a])); }
        }
    }
    img
}

/// A bar-line segment: the sweeping standing wave, drawn as a vertical band
/// with a soft sinusoidal edge so it reads as a wave rather than a wall.
pub fn conductor_bar_segment(w: u32, h: u32, rgb: (u8, u8, u8)) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w.max(2), h.max(2));
    let fw = w as f32;
    for py in 0..h {
        // A standing wave: the band breathes in and out along its length.
        let wave = ((py as f32 / 46.0).sin() * 0.5 + 0.5) * 0.35 + 0.65;
        let half = fw * 0.5 * wave;
        let cx = fw * 0.5;
        for px in 0..w {
            let dx = (px as f32 - cx).abs();
            if dx <= half {
                let edge = 1.0 - (dx / half.max(1.0));
                let a = (150.0 + 105.0 * edge) as u8;
                img.put_pixel(px, py, image::Rgba([rgb.0, rgb.1, rgb.2, a]));
            }
        }
    }
    img
}

/// Gravity-well visual for the head attack: a large translucent pull zone with
/// faint concentric rings and a bright core, so the player can see the area the
/// head's gravity reaches. `radius` is in pixels.
pub fn gravity_well_img(radius: u32, r: u8, g: u8, b: u8) -> image::RgbaImage {
    let d = ArenaPicture::side(radius);
    let mut img = image::RgbaImage::new(d, d);
    let c = d as f32 * 0.5;
    for py in 0..d {
        for px in 0..d {
            let dx = px as f32 - c + 0.5;
            let dy = py as f32 - c + 0.5;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= c {
                let a = if dist < c * 0.08 { 200 }
                    else if ((dist / ARENA_TEXELS_PER_UNIT) as i32 % 260) < 14 { 110 }
                    else { 24 };
                img.put_pixel(px, py, image::Rgba([r, g, b, a]));
            }
        }
    }
    img
}pub fn turret_img(
    body_r: u32,
    barrel_len: u32,
    barrel_w: u32,
    body_rgb: (u8, u8, u8),
    barrel_rgb: (u8, u8, u8),
) -> image::RgbaImage {
    let size = (body_r + barrel_len) * 2;
    let mut img = image::RgbaImage::new(size, size);
    let cx = size / 2;
    let cy = size / 2;
    // body circle
    for py in 0..size {
        for px in 0..size {
            let dx = px as f32 - cx as f32 + 0.5;
            let dy = py as f32 - cy as f32 + 0.5;
            if dx * dx + dy * dy <= (body_r * body_r) as f32 {
                img.put_pixel(px, py, image::Rgba([body_rgb.0, body_rgb.1, body_rgb.2, 255]));
            }
        }
    }
    // barrel rectangle extending right from body edge
    let bx_start = cx;
    let bx_end = (cx + body_r + barrel_len).min(size);
    let by_start = cy.saturating_sub(barrel_w / 2);
    let by_end = (cy + barrel_w / 2).min(size);
    for py in by_start..by_end {
        for px in bx_start..bx_end {
            img.put_pixel(px, py, image::Rgba([barrel_rgb.0, barrel_rgb.1, barrel_rgb.2, 255]));
        }
    }
    img
}


pub fn circle_img(radius: u32, r: u8, g: u8, b: u8) -> image::RgbaImage {
    let d = radius * 2;
    let mut img = image::RgbaImage::new(d, d);
    let c = radius as f32;
    for py in 0..d { for px in 0..d {
        let dx = px as f32 - c + 0.5;
        let dy = py as f32 - c + 0.5;
        if dx*dx + dy*dy <= c*c {
            img.put_pixel(px, py, image::Rgba([r, g, b, 255]));
        }
    }}
    img
}

/// Cached circle: returns `Arc<RgbaImage>` keyed by (radius, r, g, b).
/// Each unique combo is rasterized once; subsequent calls return the cached Arc.
pub fn circle_cached(radius: u32, r: u8, g: u8, b: u8) -> Arc<image::RgbaImage> {
    static CACHE: OnceLock<Mutex<HashMap<(u32, u8, u8, u8), Arc<image::RgbaImage>>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (radius, r, g, b);
    let mut guard = map.lock().unwrap();
    if let Some(cached) = guard.get(&key) {
        return cached.clone();
    }
    let img = circle_img(radius, r, g, b);
    let arc: Arc<image::RgbaImage> = Arc::new(img);
    guard.insert(key, arc.clone());
    arc
}

/// A right-pointing arrow on a transparent square, so the object's centre is
/// the rotation pivot. Used for off-screen objective indicators. `a` is the
/// alpha for the arrow body.
pub fn arrow_img(size: u32, r: u8, g: u8, b: u8, a: u8) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(size, size);
    let cy = size as f32 * 0.5;
    for py in 0..size {
        for px in 0..size {
            let x = px as f32 + 0.5;
            let y = py as f32 + 0.5;
            // u = 0 at the right tip, 1 at the left base.
            let u = ((size as f32 - x) / size as f32).clamp(0.0, 1.0);
            let half = u * cy;
            if (y - cy).abs() <= half {
                img.put_pixel(px, py, image::Rgba([r, g, b, a]));
            }
        }
    }
    img
}

pub fn gradient_rect(w: u32, h: u32, (r0,g0,b0): (u8,u8,u8), (r1,g1,b1): (u8,u8,u8)) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w, h);
    for py in 0..h {
        let t = py as f32 / h as f32;
        let r = (r0 as f32*(1.0-t) + r1 as f32*t) as u8;
        let g = (g0 as f32*(1.0-t) + g1 as f32*t) as u8;
        let b = (b0 as f32*(1.0-t) + b1 as f32*t) as u8;
        for px in 0..w { img.put_pixel(px, py, image::Rgba([r, g, b, 255])); }
    }
    img
    }

    /// Draws just the outline of a circle with the given radius (for debug overlays).
    pub fn ring_outline_img(radius: u32, r: u8, g: u8, b: u8) -> image::RgbaImage {
        let d = radius * 2;
        let mut img = image::RgbaImage::new(d, d);
        let c = radius as f32;
        let thickness = (radius as f32 * 0.025).max(4.0);
        for py in 0..d {
            for px in 0..d {
                let dx = px as f32 - c + 0.5;
                let dy = py as f32 - c + 0.5;
                let dist = (dx * dx + dy * dy).sqrt();
                if (dist - c).abs() <= thickness {
                    img.put_pixel(px, py, image::Rgba([r, g, b, 220]));
                }
            }
        }
        img
    }

pub fn bar_img(w: u32, h: u32, fill: f32, r: u8, g: u8, b: u8) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w, h);
    let filled = (w as f32 * fill.clamp(0.0, 1.0)) as u32;
    for py in 0..h { for px in 0..w {
        let c = if px == 0 || px == w-1 || py == 0 || py == h-1 {
            image::Rgba([200u8, 200, 200, 255])
        } else if px < filled {
            image::Rgba([r, g, b, 255])
        } else {
            image::Rgba([20u8, 20, 30, 200])
        };
        img.put_pixel(px, py, c);
    }}
    img
}

pub fn draw_rect(img: &mut image::RgbaImage, x: u32, y: u32, w: u32, h: u32, c: [u8; 4]) {
    let max_x = (x + w).min(img.width());
    let max_y = (y + h).min(img.height());
    for py in y..max_y {
        for px in x..max_x {
            img.put_pixel(px, py, image::Rgba(c));
        }
    }
}

pub fn draw_digit_7seg(img: &mut image::RgbaImage, x: u32, y: u32, scale: u32, digit: u8, c: [u8; 4]) {
    let seg = [
        [true,  true,  true,  true,  true,  true,  false], // 0
        [false, true,  true,  false, false, false, false], // 1
        [true,  true,  false, true,  true,  false, true ], // 2
        [true,  true,  true,  true,  false, false, true ], // 3
        [false, true,  true,  false, false, true,  true ], // 4
        [true,  false, true,  true,  false, true,  true ], // 5
        [true,  false, true,  true,  true,  true,  true ], // 6
        [true,  true,  true,  false, false, false, false], // 7
        [true,  true,  true,  true,  true,  true,  true ], // 8
        [true,  true,  true,  true,  false, true,  true ], // 9
    ];
    let d = digit.min(9) as usize;
    let th = 2 * scale;
    let w = 9 * scale;
    let h = 16 * scale;
    if seg[d][0] { draw_rect(img, x + th, y, w - 2*th, th, c); }
    if seg[d][1] { draw_rect(img, x + w - th, y + th, th, h/2 - th, c); }
    if seg[d][2] { draw_rect(img, x + w - th, y + h/2, th, h/2 - th, c); }
    if seg[d][3] { draw_rect(img, x + th, y + h - th, w - 2*th, th, c); }
    if seg[d][4] { draw_rect(img, x, y + h/2, th, h/2 - th, c); }
    if seg[d][5] { draw_rect(img, x, y + th, th, h/2 - th, c); }
    if seg[d][6] { draw_rect(img, x + th, y + h/2 - th/2, w - 2*th, th, c); }
}

// ─────────────────────────────────────────────────────────────────────────────
// Object images (with caching macro)
// ─────────────────────────────────────────────────────────────────────────────
macro_rules! cached_image {
    ($name:ident, $init:expr) => {
        pub fn $name() -> Arc<image::RgbaImage> {
            static IMG: OnceLock<Arc<image::RgbaImage>> = OnceLock::new();
            IMG.get_or_init(|| Arc::from($init)).clone()
        }
    };
}

fn pad_img_with_tuning(
    w: u32,
    h: u32,
    r: u8,
    g: u8,
    b: u8,
    corner_ratio: f32,
    source_y_stretch: f32,
) -> image::RgbaImage {
    static PAD_BASE: OnceLock<Option<image::RgbaImage>> = OnceLock::new();

    let base = PAD_BASE.get_or_init(|| {
        image::load_from_memory(
            include_bytes!("../assets/rounded_rectangle.png"),
        )
        .map(|img| {
            let rgba = img.to_rgba8();

            // Trim transparent padding so nine-slice uses the actual rounded shape,
            // not the oversized source canvas.
            let mut min_x = rgba.width();
            let mut min_y = rgba.height();
            let mut max_x = 0u32;
            let mut max_y = 0u32;
            let mut found = false;

            for y in 0..rgba.height() {
                for x in 0..rgba.width() {
                    if rgba.get_pixel(x, y)[3] > 0 {
                        found = true;
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                }
            }

            if !found {
                return rgba;
            }

            let cw = max_x.saturating_sub(min_x).saturating_add(1);
            let ch = max_y.saturating_sub(min_y).saturating_add(1);
            image::imageops::crop_imm(&rgba, min_x, min_y, cw, ch).to_image()
        })
        .ok()
    });

    if let Some(base_src) = base {
        let stretched_src: Option<image::RgbaImage> = if (source_y_stretch - 1.0).abs() > f32::EPSILON {
            let stretched_h = ((base_src.height() as f32) * source_y_stretch).round() as u32;
            let final_h = stretched_h.max(base_src.height()).max(1);
            Some(image::imageops::resize(
                base_src,
                base_src.width().max(1),
                final_h,
                image::imageops::FilterType::CatmullRom,
            ))
        } else {
            None
        };
        let src: &image::RgbaImage = stretched_src.as_ref().unwrap_or(base_src);

        let sw = src.width();
        let sh = src.height();
        if sw > 0 && sh > 0 {
            // Use 9-slice sampling so rounded corners keep their shape on wide buttons.
            let mut corner = ((sw.min(sh) as f32) * corner_ratio).round() as u32;
            let max_corner = (sw.min(sh) / 2).saturating_sub(1);
            corner = corner.clamp(1, max_corner.max(1));

            let left_d = corner.min(w / 2);
            let right_d = corner.min(w.saturating_sub(left_d));
            let top_d = corner.min(h / 2);
            let bottom_d = corner.min(h.saturating_sub(top_d));

            let center_dw = w.saturating_sub(left_d + right_d);
            let center_dh = h.saturating_sub(top_d + bottom_d);

            let left_s = corner;
            let right_s = corner;
            let top_s = corner;
            let bottom_s = corner;

            let center_sw = sw.saturating_sub(left_s + right_s);
            let center_sh = sh.saturating_sub(top_s + bottom_s);

            let mut out = image::RgbaImage::new(w, h);
            for py in 0..h {
                let sy = if py < top_d {
                    if top_d > 0 { py.saturating_mul(top_s) / top_d } else { 0 }
                } else if py >= h.saturating_sub(bottom_d) {
                    let dy = py.saturating_sub(h.saturating_sub(bottom_d));
                    let offs = if bottom_d > 0 { dy.saturating_mul(bottom_s) / bottom_d } else { 0 };
                    sh.saturating_sub(bottom_s).saturating_add(offs)
                } else {
                    let dy = py.saturating_sub(top_d);
                    let offs = if center_dh > 0 { dy.saturating_mul(center_sh) / center_dh } else { 0 };
                    top_s.saturating_add(offs)
                }
                .min(sh.saturating_sub(1));

                for px in 0..w {
                    let sx = if px < left_d {
                        if left_d > 0 { px.saturating_mul(left_s) / left_d } else { 0 }
                    } else if px >= w.saturating_sub(right_d) {
                        let dx = px.saturating_sub(w.saturating_sub(right_d));
                        let offs = if right_d > 0 { dx.saturating_mul(right_s) / right_d } else { 0 };
                        sw.saturating_sub(right_s).saturating_add(offs)
                    } else {
                        let dx = px.saturating_sub(left_d);
                        let offs = if center_dw > 0 { dx.saturating_mul(center_sw) / center_dw } else { 0 };
                        left_s.saturating_add(offs)
                    }
                    .min(sw.saturating_sub(1));

                    let p = src.get_pixel(sx, sy);
                    let luma = p[0] as f32 / 255.0;
                    let a = p[3];
                    if a == 0 {
                        out.put_pixel(px, py, image::Rgba([0, 0, 0, 0]));
                        continue;
                    }
                    let tr = (r as f32 * luma).clamp(0.0, 255.0) as u8;
                    let tg = (g as f32 * luma).clamp(0.0, 255.0) as u8;
                    let tb = (b as f32 * luma).clamp(0.0, 255.0) as u8;
                    out.put_pixel(px, py, image::Rgba([tr, tg, tb, a]));
                }
            }
            return out;
        }
    }

    // Fallback to the old procedural rounded rectangle if asset loading fails.
    let mut img = image::RgbaImage::new(w, h);
    let w_i = w as i32;
    let h_i = h as i32;
    let max_corner_r = ((w.min(h) as i32) / 2).saturating_sub(1).max(1);
    let corner_r = (((h as f32) * corner_ratio).round() as i32).clamp(1, max_corner_r);
    for py in 0..h {
        for px in 0..w {
            let x = px as i32;
            let y = py as i32;

            let in_mid_x = x >= corner_r && x < (w_i - corner_r);
            let in_mid_y = y >= corner_r && y < (h_i - corner_r);
            let inside = if in_mid_x || in_mid_y {
                true
            } else {
                let cx = if x < corner_r { corner_r } else { w_i - corner_r - 1 };
                let cy = if y < corner_r { corner_r } else { h_i - corner_r - 1 };
                let dx = x - cx;
                let dy = y - cy;
                dx * dx + dy * dy <= corner_r * corner_r
            };

            if !inside {
                img.put_pixel(px, py, image::Rgba([0, 0, 0, 0]));
                continue;
            }

            let border = px < 3 || px >= w - 3 || py < 3 || py >= h - 3;
            let (cr, cg, cb) = if border {
                (
                    r.saturating_div(2).saturating_add(90),
                    g.saturating_div(2).saturating_add(90),
                    b.saturating_div(2).saturating_add(90),
                )
            } else {
                (r, g, b)
            };
            img.put_pixel(px, py, image::Rgba([cr, cg, cb, 240]));
        }
    }
    img
}

pub fn pad_img(w: u32, h: u32, r: u8, g: u8, b: u8) -> image::RgbaImage {
    // Bounce pads: restored to a more natural old profile.
    pad_img_with_tuning(w, h, r, g, b, 0.48, 1.0)
}

cached_image!(pad_image_cached, pad_img(PAD_W as u32, PAD_H as u32, C_PAD.0, C_PAD.1, C_PAD.2));


pub fn spinner_img(w: u32, h: u32, base_r: u8, base_g: u8, base_b: u8) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w, h);
    for py in 0..h { for px in 0..w {
        let cx = w as f32 * 0.5;
        let cy = h as f32 * 0.5;
        let dx = px as f32 - cx;
        let dy = py as f32 - cy;
        let radial = (dx*dx + dy*dy).sqrt();
        let edge = radial > (w.min(h) as f32 * 0.45);
        let stripe = ((px / 8) + (py / 8)) % 2 == 0;
        let (r, g, b) = if edge {
            (255, 235, 230)
        } else if stripe {
            (base_r, base_g, base_b)
        } else {
            (
                base_r.saturating_sub(35),
                base_g.saturating_sub(30),
                base_b.saturating_sub(25),
            )
        };
        img.put_pixel(px, py, image::Rgba([r, g, b, 245]));
    }}
    img
}
cached_image!(spinner_image_cached, spinner_img(SPINNER_W as u32, SPINNER_H as u32, C_SPINNER.0, C_SPINNER.1, C_SPINNER.2));

/// Cached spinner image keyed by (w, h, r, g, b).
pub fn spinner_cached(w: u32, h: u32, r: u8, g: u8, b: u8) -> Arc<image::RgbaImage> {
    static CACHE: OnceLock<Mutex<HashMap<(u32, u32, u8, u8, u8), Arc<image::RgbaImage>>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (w, h, r, g, b);
    let mut guard = map.lock().unwrap();
    if let Some(cached) = guard.get(&key) {
        return cached.clone();
    }
    let img = spinner_img(w, h, r, g, b);
    let arc: Arc<image::RgbaImage> = Arc::new(img);
    guard.insert(key, arc.clone());
    arc
}

pub fn flip_img(w: u32, h: u32) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w, h);
    for py in 0..h { for px in 0..w {
        let border = px < 2 || py < 2 || px >= w-2 || py >= h-2;
        let diag = ((px as i32 - py as i32).abs() < 4) || (((w - px - 1) as i32 - py as i32).abs() < 4);
        let c = if border {
            [255, 255, 220, 255]
        } else if diag {
            [255, 170, 90, 240]
        } else {
            [C_FLIP.0, C_FLIP.1, C_FLIP.2, 220]
        };
        img.put_pixel(px, py, image::Rgba(c));
    }}
    img
}
cached_image!(flip_image_cached, flip_img(FLIP_W as u32, FLIP_H as u32));

/// Cached AnimatedSprite for the gravity-flip pickup, decoded once from space_rip.gif.
pub fn space_rip_flip_anim_cached() -> Option<AnimatedSprite> {
    static ANIM: OnceLock<AnimatedSprite> = OnceLock::new();
    Some(ANIM.get_or_init(|| {
        let bytes = include_bytes!("../assets/space_rip.gif");
        AnimatedSprite::new(bytes, (FLIP_ANIM_W, FLIP_ANIM_H), 12.0)
            .unwrap_or_else(|_| AnimatedSprite::from_frames(
                vec![image::RgbaImage::from_pixel(FLIP_ANIM_W as u32, FLIP_ANIM_H as u32, image::Rgba([C_FLIP.0, C_FLIP.1, C_FLIP.2, 220]))],
                (FLIP_ANIM_W, FLIP_ANIM_H),
                1.0,
            ))
    }).clone())
}

pub fn gate_img(w: u32, h: u32) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w, h);
    for py in 0..h { for px in 0..w {
        let border = px < 4 || px >= w - 4 || py < 4 || py >= h - 4;
        let stripe = (py / 16) % 2 == 0;
        let (r, g, b) = if border {
            (255, 190, 190)
        } else if stripe {
            (210, 70, 70)
        } else {
            (170, 45, 45)
        };
        img.put_pixel(px, py, image::Rgba([r, g, b, 245]));
    }}
    img
}
cached_image!(gate_top_image_cached, gate_img(GATE_W as u32, GATE_TOP_SEG_H as u32));
cached_image!(gate_bot_image_cached, gate_img(GATE_W as u32, GATE_BOT_SEG_H as u32));

pub fn pause_overlay_img() -> image::RgbaImage {
    // A FLAT TINT. It is stretched to the overlay object's own size, which is
    // where the safe-area overscan actually comes from — the texture does not
    // need to be that size, and a single colour has nothing to resolve.
    //
    // This used to rasterise `VW + 800` by `VH`: 4640 x 2160, ten million
    // pixels of identical black, built during scene construction. It was also
    // the first thing to blow past a phone's 4096 texture limit, which is the
    // validation error that aborted the Android build at launch.
    let mut img = image::RgbaImage::new(2, 2);
    // Midnight, as the menus are.
    draw_rect(&mut img, 0, 0, 2, 2, [8, 5, 24, 200]);
    img
}

pub fn pause_title_img() -> image::RgbaImage {
    let scale = 14u32;
    let text = "PAUSED";
    let text_w = text.len() as u32 * 6 * scale;
    let text_h = 5 * scale;
    let w = text_w + scale * 4;
    let h = text_h + scale * 2;
    let mut img = image::RgbaImage::new(w, h);
    let tx = (w - text_w) / 2;
    let ty = (h - text_h) / 2;
    draw_word(&mut img, tx, ty, scale, text, [255, 255, 255, 255]);
    img
}

fn draw_word(img: &mut image::RgbaImage, x: u32, y: u32, scale: u32, text: &str, color: [u8; 4]) {
    let mut cx = x;
    for ch in text.bytes() {
        draw_block_char(img, cx, y, scale, ch, color);
        cx += 6 * scale;
    }
}

pub(crate) fn draw_block_char(img: &mut image::RgbaImage, x: u32, y: u32, s: u32, ch: u8, c: [u8; 4]) {
    let glyph: [u8; 25] = match ch {
        b'A' => [0,1,1,1,0, 1,0,0,0,1, 1,1,1,1,1, 1,0,0,0,1, 1,0,0,0,1],
        b'D' => [1,1,1,1,0, 1,0,0,0,1, 1,0,0,0,1, 1,0,0,0,1, 1,1,1,1,0],
        b'E' => [1,1,1,1,1, 1,0,0,0,0, 1,1,1,1,0, 1,0,0,0,0, 1,1,1,1,1],
        b'G' => [0,1,1,1,1, 1,0,0,0,0, 1,0,1,1,1, 1,0,0,0,1, 0,1,1,1,1],
        b'I' => [1,1,1,1,1, 0,0,1,0,0, 0,0,1,0,0, 0,0,1,0,0, 1,1,1,1,1],
        b'M' => [1,0,0,0,1, 1,1,0,1,1, 1,0,1,0,1, 1,0,0,0,1, 1,0,0,0,1],
        b'N' => [1,0,0,0,1, 1,1,0,0,1, 1,0,1,0,1, 1,0,0,1,1, 1,0,0,0,1],
        b'P' => [1,1,1,1,0, 1,0,0,0,1, 1,1,1,1,0, 1,0,0,0,0, 1,0,0,0,0],
        b'R' => [1,1,1,1,0, 1,0,0,0,1, 1,1,1,1,0, 1,0,1,0,0, 1,0,0,1,0],
        b'S' => [0,1,1,1,1, 1,0,0,0,0, 0,1,1,1,0, 0,0,0,0,1, 1,1,1,1,0],
        b'T' => [1,1,1,1,1, 0,0,1,0,0, 0,0,1,0,0, 0,0,1,0,0, 0,0,1,0,0],
        b'U' => [1,0,0,0,1, 1,0,0,0,1, 1,0,0,0,1, 1,0,0,0,1, 0,1,1,1,0],
        b'W' => [1,0,0,0,1, 1,0,0,0,1, 1,0,1,0,1, 1,1,0,1,1, 1,0,0,0,1],
        b' ' => [0; 25],
        _ => [0; 25],
    };
    for gy in 0..5u32 {
        for gx in 0..5u32 {
            if glyph[(gy * 5 + gx) as usize] == 1 {
                draw_rect(img, x + gx * s, y + gy * s, s, s, c);
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Space zone images
// ─────────────────────────────────────────────────────────────────────────────

/// Rocket pad image: teal/cyan panel with three upward-pointing arrow chevrons.
/// The image is (w × h) pixels, tinted by (r, g, b).
pub fn rocket_pad_img(w: u32, h: u32, r: u8, g: u8, b: u8) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w, h);
    // Background fill — semi-transparent dark panel
    draw_rect(&mut img, 0, 0, w, h, [12, 12, 18, 240]);
    // Top and bottom glow edge
    draw_rect(&mut img, 0, 0, w, 5, [r, g, b, 240]);
    draw_rect(&mut img, 0, h.saturating_sub(5), w, 5, [r, g, b, 180]);
    draw_rect(&mut img, 0, 0, 4, h, [r, g, b, 120]);
    draw_rect(&mut img, w.saturating_sub(4), 0, 4, h, [r, g, b, 120]);

    // Bright center stripe
    let mid_h = h / 2;
    draw_rect(&mut img, 0, mid_h.saturating_sub(3), w, 6, [r, g, b, 60]);

    // Three chevron arrows pointing upward
    let arrow_count = 3u32;
    let arrow_w = w / (arrow_count * 2 + 1);
    let arrow_h = (h as f32 * 0.55) as u32;
    let gap = arrow_w;
    let total_arrow_w = arrow_count * arrow_w + (arrow_count - 1) * gap;
    let start_x = (w - total_arrow_w) / 2;

    for i in 0..arrow_count {
        let ax = start_x + i * (arrow_w + gap);
        let ay = (h - arrow_h) / 2;
        // Chevron: draw from bottom-left to tip, then tip to bottom-right
        let mid_x = ax + arrow_w / 2;
        let tip_y = ay;
        let base_y = ay + arrow_h;
        // Left side of chevron
        for t in 0..arrow_h {
            let tx = ax + (t * (arrow_w / 2)) / arrow_h.max(1);
            let ty = base_y - t;
            if tx < w && ty < h {
                let bright = (r as f32 * 1.4).min(255.0) as u8;
                let bg_val = (g as f32 * 1.4).min(255.0) as u8;
                let bb_val = (b as f32 * 1.4).min(255.0) as u8;
                draw_rect(&mut img, tx, ty, 4, 4, [bright, bg_val, bb_val, 240]);
            }
        }
        // Right side of chevron
        for t in 0..arrow_h {
            let tx = mid_x + (t * (arrow_w / 2)) / arrow_h.max(1);
            let ty = tip_y + t;
            if tx < w && ty < h {
                let bright = (r as f32 * 1.4).min(255.0) as u8;
                let bg_val = (g as f32 * 1.4).min(255.0) as u8;
                let bb_val = (b as f32 * 1.4).min(255.0) as u8;
                draw_rect(&mut img, tx, ty, 4, 4, [bright, bg_val, bb_val, 240]);
            }
        }
        let _ = (mid_x, tip_y);
    }

    img
}

/// Cached rocket pad image. Returns `Arc<RgbaImage>` keyed by (w, h, r, g, b).
pub fn rocket_pad_image_cached() -> Arc<image::RgbaImage> {
    static CACHE: OnceLock<Arc<image::RgbaImage>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Arc::new(rocket_pad_img(
            ROCKET_PAD_W as u32,
            ROCKET_PAD_H as u32,
            C_ROCKET_PAD.0,
            C_ROCKET_PAD.1,
            C_ROCKET_PAD.2,
        ))
    }).clone()
}

/// Planet image: a filled body circle (radius `visual_r`) centered inside a
/// larger image of radius `gravity_r`, with a faint ring at the gravity boundary.
/// The image dimensions are `(gravity_r * 2) × (gravity_r * 2)`.
pub fn planet_img(visual_r: f32, gravity_r: f32, r: u8, g: u8, b: u8) -> image::RgbaImage {
    let d = (gravity_r * 2.0).ceil().max(2.0) as u32;
    let mut img = image::RgbaImage::new(d, d);
    let ctr = gravity_r;

    // Gravity field ring: very subtle, just a thin semi-transparent outline
    let ring_thickness = 3.0f32;
    let ring_r = gravity_r - ring_thickness * 0.5;

    // Planet body with radial gradient (brighter core, darker limb)
    let vis_r_sq = visual_r * visual_r;
    let grav_r_sq = gravity_r * gravity_r;
    let _ = grav_r_sq;

    for py in 0..d {
        for px in 0..d {
            let dx = px as f32 + 0.5 - ctr;
            let dy = py as f32 + 0.5 - ctr;
            let dist_sq = dx * dx + dy * dy;
            let dist = dist_sq.sqrt();

            if dist_sq <= vis_r_sq {
                // Inside planet body — radial gradient (bright center → dark edge)
                let t = (dist / visual_r).clamp(0.0, 1.0);
                // Quadratic falloff: bright at center, atmospheric haze at limb
                let luma = 1.0 - t * t * 0.62;
                // Subtle color variation: cooler top, warmer bottom
                let latitude = 1.0 - (dy / visual_r + 1.0) * 0.5; // 0 = south, 1 = north
                let band_shift = (latitude * std::f32::consts::PI * 3.0).sin() * 0.08;
                let pr = ((r as f32 * (luma + band_shift)).clamp(0.0, 255.0)) as u8;
                let pg = ((g as f32 * luma).clamp(0.0, 255.0)) as u8;
                let pb = ((b as f32 * (luma - band_shift * 0.5)).clamp(0.0, 255.0)) as u8;
                // Atmosphere edge: thin bright fringe just inside limb
                let atmos = if t > 0.88 { ((t - 0.88) / 0.12 * 60.0) as u8 } else { 0 };
                let fr = pr.saturating_add(atmos / 3);
                let fg = pg.saturating_add(atmos / 2);
                let fb = pb.saturating_add(atmos);
                img.put_pixel(px, py, image::Rgba([fr, fg, fb, 255]));
            } else if (dist - ring_r).abs() < ring_thickness {
                // Gravity field ring: very faint outline
                let t = 1.0 - (dist - ring_r).abs() / ring_thickness;
                let alpha = (t * 38.0) as u8;
                img.put_pixel(px, py, image::Rgba([r, g, b, alpha]));
            }
        }
    }
    img
}

/// Cached planet image. Returns `Arc<RgbaImage>` keyed by (visual_r_bits, gravity_r_bits, r, g, b).
pub fn planet_img_cached(visual_r: f32, gravity_r: f32, r: u8, g: u8, b: u8) -> Arc<image::RgbaImage> {
    static CACHE: OnceLock<Mutex<HashMap<(u32, u32, u8, u8, u8), Arc<image::RgbaImage>>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (visual_r.to_bits(), gravity_r.to_bits(), r, g, b);
    let mut guard = map.lock().unwrap();
    if let Some(cached) = guard.get(&key) {
        return cached.clone();
    }
    let img: Arc<image::RgbaImage> = planet_img(visual_r, gravity_r, r, g, b).into();
    guard.insert(key, img.clone());
    img
}

/// Black hole image: deeply dark concentric fade-rings.
/// `radius` = total image half-size. Gravity extent = full radius.
pub fn black_hole_img(radius: f32) -> image::RgbaImage {
    let d = (radius * 2.0).ceil().max(2.0) as u32;
    let mut img = image::RgbaImage::new(d, d);
    let ctr = radius;
    let event_horizon_r = radius * 0.22;
    let inner_halo_r    = radius * 0.44;

    for py in 0..d {
        for px in 0..d {
            let dx = px as f32 + 0.5 - ctr;
            let dy = py as f32 + 0.5 - ctr;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > radius { continue; }

            let t = dist / radius; // 0=center, 1=edge

            // Deep event horizon: near-black with barely-visible dark purple tinge
            let alpha = if dist <= event_horizon_r {
                // Solid dark core
                let t_core = dist / event_horizon_r;
                // Slight visibility so it's not invisible on space bg
                (20.0 + t_core * 18.0) as u8
            } else if dist <= inner_halo_r {
                // Dim accretion fringe
                let t_halo = (dist - event_horizon_r) / (inner_halo_r - event_horizon_r);
                (38.0 - t_halo * 22.0) as u8
            } else {
                // Outer subtle gradient ring
                let t_outer = (dist - inner_halo_r) / (radius - inner_halo_r);
                (16.0 * (1.0 - t_outer * t_outer)) as u8
            };

            let pr = (C_BLACKHOLE.0 as f32 * (1.0 - t * 0.5)) as u8;
            let pg = (C_BLACKHOLE.1 as f32) as u8;
            let pb = ((C_BLACKHOLE.2 as f32) + t * 20.0).min(60.0) as u8;
            img.put_pixel(px, py, image::Rgba([pr, pg, pb, alpha]));
        }
    }
    img
}

/// Cached black hole image keyed by radius bits.
pub fn black_hole_img_cached(radius: f32) -> Arc<image::RgbaImage> {
    static CACHE: OnceLock<Mutex<HashMap<u32, Arc<image::RgbaImage>>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = radius.to_bits();
    let mut guard = map.lock().unwrap();
    if let Some(cached) = guard.get(&key) {
        return cached.clone();
    }
    let img: Arc<image::RgbaImage> = black_hole_img(radius).into();
    guard.insert(key, img.clone());
    img
}

/// Oxygen bar image. `fill` is 0.0 (empty) to 1.0 (full).
/// Color blends green → yellow → red as fill decreases. The game draws it as
/// `hud_pictures::OxygenGauge`; this one picture is the reference its test matches.
#[cfg(test)]
pub fn oxygen_bar_img(fill: f32, w: u32, h: u32) -> image::RgbaImage {
    let fill = fill.clamp(0.0, 1.0);
    let mut img = image::RgbaImage::new(w, h);
    draw_rect(&mut img, 0, 0, w, h, [15, 18, 28, 210]);
    draw_rect(&mut img, 0, 0, w, 2, [180, 180, 200, 255]);
    draw_rect(&mut img, 0, h.saturating_sub(2), w, 2, [180, 180, 200, 255]);
    draw_rect(&mut img, 0, 0, 2, h, [180, 180, 200, 255]);
    draw_rect(&mut img, w.saturating_sub(2), 0, 2, h, [180, 180, 200, 255]);

    let bar_color = crate::hud_pictures::OxygenGauge::colour(fill);

    let inner_w = w.saturating_sub(4);
    let inner_h = h.saturating_sub(4);
    let filled_w = ((inner_w as f32 * fill) as u32).min(inner_w);
    draw_rect(&mut img, 2, 2, filled_w, inner_h, bar_color);

    // "O2" label on the left
    let scale = (h / 6).max(2);
    let label_x = 8u32;
    let label_y = h / 2 - scale * 2;
    draw_block_char(&mut img, label_x, label_y, scale, b'O', [220, 220, 240, 220]);

    img
}

/// Placeholder heart-row HUD. `full` of `max` hearts are filled (red); the rest
/// are dim. Replace with real heart art later.
pub fn hearts_img(full: u32, max: u32) -> image::RgbaImage {
    use crate::constants::{HEART_W, HEART_H, HEART_GAP, C_HEART_FULL, C_HEART_EMPTY};
    let max = max.max(1);
    let w = HEART_W.max(1.0) as u32;
    let h = HEART_H.max(1.0) as u32;
    let gap = HEART_GAP.max(1.0) as u32;
    let total_w = w * max + gap * max.saturating_sub(1);
    let mut img = image::RgbaImage::new(total_w.max(1), h);
    for i in 0..max {
        let c = if i < full { C_HEART_FULL } else { C_HEART_EMPTY };
        draw_heart(&mut img, i * (w + gap), 0, w, h, c);
    }
    img
}

/// One full pixel-art heart, `w` x `h` (the SECOND WIND pop).
pub fn big_heart_img(w: u32, h: u32) -> image::RgbaImage {
    let mut img = image::RgbaImage::new(w.max(1), h.max(1));
    draw_heart(&mut img, 0, 0, w, h, crate::constants::C_HEART_FULL);
    img
}

/// A pixel-art heart, to match the game's pixel art: drawn on a 13x12 grid
/// (scaled up with hard edges), with a dark outline, a shaded body, a bright
/// highlight on the upper left lobe and a darker lower right. An empty heart
/// (`c` == `C_HEART_EMPTY`) is just the outline round a dark hollow.
fn draw_heart(img: &mut image::RgbaImage, x: u32, y: u32, w: u32, h: u32, c: (u8, u8, u8)) {
    // o outline, b body, d shade, l light, w shine
    const G: [&str; 12] = [
        "..ooo...ooo..",
        ".olllo.obbbo.",
        "olwwlbobbbbbo",
        "olwlbbbbbbbbo",
        "olbbbbbbbbbdo",
        "obbbbbbbbbbdo",
        ".obbbbbbbbdo.",
        "..obbbbbbddo.",
        "...obbbbddo..",
        "....obbddo...",
        ".....oddo....",
        "......oo.....",
    ];
    let empty = c == C_HEART_EMPTY;
    let (gw, gh) = (13u32, 12u32);
    for py in 0..h {
        for px in 0..w {
            let gx = (px * gw / w.max(1)).min(gw - 1) as usize;
            let gy = (py * gh / h.max(1)).min(gh - 1) as usize;
            let ch = G[gy].as_bytes()[gx];
            let rgba = match (ch, empty) {
                (b'o', false) => [70, 12, 26, 255],
                (b'o', true) => [96, 70, 90, 235],
                (b'.', _) => continue,
                (_, true) => [34, 22, 36, 200],
                (b'w', _) => [255, 236, 236, 255],
                (b'l', _) => [255, 120, 132, 255],
                (b'd', _) => [176, 30, 58, 255],
                _ => [c.0, c.1, c.2, 255],
            };
            img.put_pixel(x + px, y + py, image::Rgba(rgba));
        }
    }
}

/// Cached static render of `oxygencanister.png` at a fixed display size. Loaded
/// once and reused across all space oxygen pickups (no per-object decode).
static OXYGEN_CANISTER: OnceLock<Arc<image::RgbaImage>> = OnceLock::new();
pub fn oxygen_canister_img() -> Arc<image::RgbaImage> {
    OXYGEN_CANISTER.get_or_init(|| {
        let bytes: &[u8] = include_bytes!("../assets/oxygencanister.png");
        match image::load_from_memory(bytes) {
            Ok(img) => {
                let img = img.to_rgba8();
                let scaled = image::imageops::resize(&img, 176, 176, image::imageops::FilterType::Triangle);
                Arc::new(scaled)
            }
            Err(_) => Arc::new(image::RgbaImage::from_pixel(176, 176, image::Rgba([120, 220, 255, 255]))),
        }
    }).clone()
}

/// Frame 0 of techbouncernew.gif processed with the **exact same** pipeline as
/// `decode_tech_bounce_frames_stretched` (union crop bounds across all frames,
/// then crop+scale+top-anchor to PAD_W×PAD_H).  This is the definitive
/// resting-state RGBA for the pad collision outline — it matches what the
/// renderer actually draws for the dormant pad.
pub fn pad_gif_frame0_cached() -> Arc<image::RgbaImage> {
    static CACHE: OnceLock<Arc<image::RgbaImage>> = OnceLock::new();
    CACHE.get_or_init(|| {
        use crate::constants::{ASSET_TECH_BOUNCE_GIF, PAD_W, PAD_H};
        let out_w = PAD_W.max(1.0).round() as u32;
        let out_h = PAD_H.max(1.0).round() as u32;

        let decoded: Option<image::RgbaImage> = (|| {
            use image::{AnimationDecoder, ImageDecoder};
            let cursor = std::io::Cursor::new(ASSET_TECH_BOUNCE_GIF);
            let decoder = image::codecs::gif::GifDecoder::new(cursor).ok()?;
            let (gif_w, gif_h) = decoder.dimensions();
            if gif_w == 0 || gif_h == 0 { return None; }

            let frames = decoder.into_frames().collect_frames().ok()?;
            if frames.is_empty() { return None; }

            // Composite frames in order, keeping each accumulated canvas.
            let mut composed = image::RgbaImage::from_pixel(
                gif_w, gif_h, image::Rgba([0, 0, 0, 0]),
            );
            let mut composed_frames: Vec<image::RgbaImage> = Vec::with_capacity(frames.len());
            for frame in &frames {
                image::imageops::overlay(
                    &mut composed,
                    frame.buffer(),
                    frame.left() as i64,
                    frame.top() as i64,
                );
                composed_frames.push(composed.clone());
            }

            // Union crop bounds across ALL frames (same as visual path).
            let mut min_x = gif_w;
            let mut min_y = gif_h;
            let mut max_x = 0u32;
            let mut max_y = 0u32;
            let mut found = false;
            for frame in &composed_frames {
                for y in 0..frame.height() {
                    for x in 0..frame.width() {
                        if frame.get_pixel(x, y)[3] > 0 {
                            found = true;
                            min_x = min_x.min(x);
                            min_y = min_y.min(y);
                            max_x = max_x.max(x);
                            max_y = max_y.max(y);
                        }
                    }
                }
            }

            let crop_bounds = if found {
                let pad = 2u32;
                let crop_x = min_x.saturating_sub(pad);
                let crop_y = min_y.saturating_sub(pad);
                let crop_right  = (max_x + pad).min(gif_w.saturating_sub(1));
                let crop_bottom = (max_y + pad).min(gif_h.saturating_sub(1));
                (
                    crop_x,
                    crop_y,
                    crop_right.saturating_sub(crop_x).saturating_add(1),
                    crop_bottom.saturating_sub(crop_y).saturating_add(1),
                )
            } else {
                (0, 0, gif_w.max(1), gif_h.max(1))
            };

            let draw_w = ((out_w as f32) * (crop_bounds.2 as f32 / gif_w.max(1) as f32))
                .round()
                .clamp(1.0, out_w as f32) as u32;
            let draw_h = ((draw_w as f32) * (crop_bounds.3 as f32 / crop_bounds.2.max(1) as f32))
                .round()
                .clamp(1.0, out_h as f32) as u32;
            let offset_x = (out_w.saturating_sub(draw_w) / 2) as i64;

            // Apply crop+scale only to frame 0.
            let frame0 = composed_frames.into_iter().next()?;
            let cropped = image::imageops::crop_imm(
                &frame0,
                crop_bounds.0, crop_bounds.1,
                crop_bounds.2, crop_bounds.3,
            ).to_image();
            let scaled = image::imageops::resize(
                &cropped, draw_w, draw_h,
                image::imageops::FilterType::Nearest,
            );
            let mut framed = image::RgbaImage::from_pixel(out_w, out_h, image::Rgba([0, 0, 0, 0]));
            image::imageops::overlay(&mut framed, &scaled, offset_x, 0i64);
            Some(framed)
        })();

        Arc::new(decoded.unwrap_or_else(|| {
            image::RgbaImage::from_pixel(out_w, out_h, image::Rgba([0, 0, 0, 0]))
        }))
    }).clone()
}

// ── Solar flare imagery ──────────────────────────────────────────────────────

/// Soft radial dome drawn over a shielded node. Bright at the rim and hollow in
/// the middle, so the node itself and anything the player needs to see inside
/// the shelter stay readable.
pub fn shield_dome_img() -> Arc<image::RgbaImage> {
    static IMG: OnceLock<Arc<image::RgbaImage>> = OnceLock::new();
    IMG.get_or_init(|| {
        const N: u32 = 256;
        let c = (N as f32 - 1.0) * 0.5;
        let mut img = image::RgbaImage::from_pixel(N, N, image::Rgba([0, 0, 0, 0]));
        for y in 0..N {
            for x in 0..N {
                let dx = x as f32 - c;
                let dy = y as f32 - c;
                let d = (dx * dx + dy * dy).sqrt() / c;
                if d > 1.0 {
                    continue;
                }
                // Interior haze plus a bright rim band just inside the edge.
                let haze = (1.0 - d).powf(2.2) * 0.30;
                let rim = (1.0 - ((d - 0.93) / 0.07).abs()).max(0.0).powf(1.4);
                let a = (haze + rim * 0.95).clamp(0.0, 1.0);
                img.put_pixel(x, y, image::Rgba([255, 255, 255, (a * 255.0) as u8]));
            }
        }
        Arc::new(img)
    })
    .clone()
}

// ── Serpent ──────────────────────────────────────────────────────────────────
//
// Jade plating with amber seams. The palette is doing work, not decoration: the
// Colossus is violet/blue, so jade separates the two fights at a glance, and
// amber is the only warm colour on a blue-black starfield — which makes the
// seams read as "target this" without a separate marker ring.
//
// The seam brightness IS the vulnerability cue. A segment whose plating is
// closed shows a dim seam; an exposed one burns. That keeps the readable state
// on the body itself rather than on an overlay that can drift out of alignment.

/// One round body segment: a plated disc with a bright seam ring.
///
/// `seam` is 0.0 (armoured, dim) to 1.0 (exposed, burning), so the same builder
/// covers both states and they cannot disagree about the silhouette.
pub fn serpent_segment(size: u32, seam: f32) -> image::RgbaImage {
    let s = size.max(2) as f32;
    let mut img = image::RgbaImage::new(size.max(2), size.max(2));
    let seam = seam.clamp(0.0, 1.0);
    let cx = s * 0.5;
    let cy = s * 0.5;

    // Outer plate.
    fill_circle(&mut img, cx, cy, s * 0.46, [34, 92, 74, 255]);
    // Inner plate, slightly offset so the disc reads as domed rather than flat.
    fill_circle(&mut img, cx, cy - s * 0.02, s * 0.36, [52, 130, 100, 255]);

    // Amber seam ring: the joint between this segment and the next.
    let a = (70.0 + 185.0 * seam) as u8;
    let g = (120.0 + 80.0 * seam) as u8;
    let ring_r = s * 0.30;
    let ring_w = s * 0.05 + s * 0.03 * seam;
    for py in 0..img.height() {
        for px in 0..img.width() {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if (d - ring_r).abs() <= ring_w {
                img.put_pixel(px, py, image::Rgba([255, g, 60, a]));
            }
        }
    }
    // Core light, brightest when exposed.
    fill_circle(&mut img, cx, cy, s * 0.10, [255, (170.0 + 60.0 * seam) as u8, 70, a]);
    img
}

/// The head: an armoured wedge with a split jaw and two amber eyes. Drawn
/// pointing RIGHT (0 degrees) so the fight can rotate it along its heading.
pub fn serpent_head(size: u32) -> image::RgbaImage {
    let s = size.max(2) as f32;
    let mut img = image::RgbaImage::new(size.max(2), size.max(2));
    let cx = s * 0.5;
    let cy = s * 0.5;

    // Skull mass.
    fill_circle(&mut img, cx - s * 0.04, cy, s * 0.40, [40, 104, 82, 255]);
    // Snout wedge, pushed toward the facing edge.
    fill_rounded_rect(&mut img, cx + s * 0.10, cy - s * 0.16, s * 0.36, s * 0.32, s * 0.10,
        [52, 130, 100, 255]);
    // Split jaw: two plates with a dark gap, so the mouth reads even when shut.
    fill_rounded_rect(&mut img, cx + s * 0.16, cy - s * 0.19, s * 0.30, s * 0.11, s * 0.05,
        [30, 82, 66, 255]);
    fill_rounded_rect(&mut img, cx + s * 0.16, cy + s * 0.08, s * 0.30, s * 0.11, s * 0.05,
        [30, 82, 66, 255]);
    // Brow crests.
    fill_rounded_rect(&mut img, cx - s * 0.30, cy - s * 0.34, s * 0.26, s * 0.10, s * 0.05,
        [28, 76, 60, 255]);
    fill_rounded_rect(&mut img, cx - s * 0.30, cy + s * 0.24, s * 0.26, s * 0.10, s * 0.05,
        [28, 76, 60, 255]);
    // Eyes.
    fill_circle(&mut img, cx + s * 0.02, cy - s * 0.14, s * 0.055, [255, 190, 70, 255]);
    fill_circle(&mut img, cx + s * 0.02, cy + s * 0.14, s * 0.055, [255, 190, 70, 255]);
    img
}

/// The tail: a tapered segment with a thruster bell. The thruster is the reason
/// the tail is the piece that launches itself, so it has to be legible as one.
pub fn serpent_tail(size: u32, burn: f32) -> image::RgbaImage {
    let s = size.max(2) as f32;
    let mut img = image::RgbaImage::new(size.max(2), size.max(2));
    let burn = burn.clamp(0.0, 1.0);
    let cx = s * 0.5;
    let cy = s * 0.5;

    // Body taper: three shrinking discs toward the trailing edge.
    fill_circle(&mut img, cx + s * 0.14, cy, s * 0.34, [40, 104, 82, 255]);
    fill_circle(&mut img, cx - s * 0.06, cy, s * 0.26, [34, 92, 74, 255]);
    fill_circle(&mut img, cx - s * 0.24, cy, s * 0.17, [28, 78, 62, 255]);
    // Thruster bell at the trailing tip.
    fill_rounded_rect(&mut img, s * 0.06, cy - s * 0.13, s * 0.16, s * 0.26, s * 0.06,
        [24, 68, 56, 255]);
    // Exhaust, bright while the launch is charging.
    if burn > 0.01 {
        let a = (90.0 + 165.0 * burn) as u8;
        fill_circle(&mut img, s * 0.10, cy, s * 0.12 * (0.6 + 0.6 * burn), [255, 170, 60, a]);
        fill_circle(&mut img, s * 0.03, cy, s * 0.07 * (0.5 + 0.9 * burn), [255, 235, 170, a]);
    }
    img
}

pub fn serpent_segment_cached(size: u32, seam_step: u32) -> Arc<image::RgbaImage> {
    // Cached per quantised seam step: the seam animates continuously, and
    // rasterising a fresh disc every frame for every segment is exactly the
    // per-frame cost the gaze beam taught us to avoid.
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<(u32, u32), Arc<image::RgbaImage>>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    CACHE.with(|m| {
        m.borrow_mut()
            .entry((size, seam_step))
            .or_insert_with(|| Arc::new(serpent_segment(size, seam_step as f32 / SERPENT_SEAM_STEPS as f32)))
            .clone()
    })
}

/// The Serpent's joint: a ribbed metal shaft joining one plate to the next,
/// the body's violet seam glowing along it. Very wide for its height, and
/// even along its length: the renderer fills a box by cropping an image to
/// it, so whatever length a joint is drawn at it crops only along the shaft.
pub fn serpent_link() -> Arc<image::RgbaImage> {
    static I: std::sync::OnceLock<Arc<image::RgbaImage>> = std::sync::OnceLock::new();
    I.get_or_init(|| {
        let (w, h) = (1024u32, 64u32);
        Arc::new(image::RgbaImage::from_fn(w, h, |x, y| {
            let v = (y as f32 + 0.5) / h as f32 * 2.0 - 1.0; // -1 top .. 1 bottom
            if v.abs() > 1.0 { return image::Rgba([0, 0, 0, 0]); }
            // A round shaft: lit from above, dark underneath.
            let shade = (1.0 - v * v).sqrt() * (0.75 - 0.35 * v);
            let base = 70.0 + 120.0 * shade;
            // Collars every so often, a groove between.
            let rib = ((x as f32 / 22.0) * std::f32::consts::TAU).cos();
            let collar = if rib > 0.82 { 28.0 } else if rib < -0.9 { -24.0 } else { 0.0 };
            let g = (base + collar).clamp(20.0, 230.0);
            let mut c = [g * 0.96, g * 0.97, g * 1.04];
            // The seam's glow along its middle.
            let seam = (-(v / 0.14).powi(2)).exp();
            c = [c[0] + 150.0 * seam, c[1] + 60.0 * seam, c[2] + 255.0 * seam];
            // Dark outline, as the plates have.
            let edge = ((v.abs() - 0.86) / 0.14).clamp(0.0, 1.0);
            c = [c[0] * (1.0 - edge * 0.85), c[1] * (1.0 - edge * 0.85), c[2] * (1.0 - edge * 0.85)];
            image::Rgba([c[0].min(255.0) as u8, c[1].min(255.0) as u8, c[2].min(255.0) as u8, 255])
        }))
    }).clone()
}

/// Quantisation of the seam glow. Eight steps is smooth enough that the pulse
/// reads as continuous and small enough that the cache stays tiny.
pub const SERPENT_SEAM_STEPS: u32 = 8;

pub fn serpent_head_cached(size: u32) -> Arc<image::RgbaImage> {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(u32, Arc<image::RgbaImage>)>> =
            const { std::cell::RefCell::new(None) };
    }
    CACHE.with(|m| {
        let mut m = m.borrow_mut();
        if let Some((sz, img)) = m.as_ref() { if *sz == size { return img.clone(); } }
        let img = Arc::new(serpent_head(size));
        *m = Some((size, img.clone()));
        img
    })
}

pub fn serpent_tail_cached(size: u32, burn_step: u32) -> Arc<image::RgbaImage> {
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<(u32, u32), Arc<image::RgbaImage>>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    CACHE.with(|m| {
        m.borrow_mut()
            .entry((size, burn_step))
            .or_insert_with(|| Arc::new(serpent_tail(size, burn_step as f32 / SERPENT_SEAM_STEPS as f32)))
            .clone()
    })
}

#[cfg(test)]
mod sky_star_tests {
    use super::*;

    /// The sky's stars are the engine's starfield, and shrunk into a smaller picture every star
    /// pixel shows there at least as bright.
    #[test]
    fn sky_stars_are_the_screen_stars_kept_bright() {
        let screen = (VW as u32, VH as u32);
        let full = SkyStars::field(screen);
        let engine = quartz::star_field(screen.0, screen.1, STARFIELD_STAR_COUNT, 0xCAFE_BABE);
        let differing = full.pixels().zip(engine.image.pixels()).filter(|(ours, theirs)| ours != theirs).count();
        assert!(differing < 40, "{differing} pixels differ from the engine's starfield (only overlapping stars may)");
        let small = SkyStars::field(SCREEN_PICTURE);
        for (x, y, star) in full.enumerate_pixels().filter(|(_, _, p)| p[0] > 20) {
            let shown = small.get_pixel(x * SCREEN_PICTURE.0 / screen.0, y * SCREEN_PICTURE.1 / screen.1);
            assert!(shown[0] >= star[0] && shown[2] >= star[2], "star at ({x}, {y}) dimmed from {star:?} to {shown:?}");
        }
    }

    /// Arena pictures are sized by the boss camera's zoom, the gravity well's rings with them.
    #[test]
    fn arena_pictures_follow_the_boss_camera_zoom() {
        assert_eq!(ArenaPicture::side(1000), (2000.0 * BOSS_CAM_ZOOM).round() as u32);
        let well = gravity_well_img(520, 120, 255, 190);
        let c = well.width() / 2;
        // A ring 260 world units out from the middle, as at a texel per unit.
        let ring = (260.0 * ARENA_TEXELS_PER_UNIT) as u32 + 2;
        assert_eq!(well.get_pixel(c + ring, c)[3], 110);
        assert_eq!(well.get_pixel(c + ring + (30.0 * ARENA_TEXELS_PER_UNIT) as u32, c)[3], 24);
    }
}
