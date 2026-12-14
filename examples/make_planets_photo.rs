//! The SKY planets from REAL planetary imagery, at the sky's own resolution
//! (3840x2160), framed like the original horizon photo
//! (`assets/aurora_earth.gif`): space above, the glow of an atmosphere, the
//! horizon 82.5% of the way down.
//!
//! Below the horizon, a camera one unit above the ground looks out over a
//! global map laid flat in perspective: at the bottom of the picture one map
//! pixel is one screen pixel (as sharp as the source allows), shrinking
//! towards the horizon through a mip chain so the distance never shimmers.
//! The map is lit by a low sun, with relief taken from its own brightness,
//! and the air thickens over it into the world's haze.
//!
//! The maps (not in the repo; ~30 MB) are Solar System Scope's
//! (https://www.solarsystemscope.com/textures/, CC BY 4.0, from NASA
//! imagery). Download them into one folder and point `PLANET_MAPS` at it:
//!
//!     8k_jupiter.jpg  8k_mars.jpg  8k_earth_daymap.jpg  8k_earth_clouds.jpg
//!     4k_venus_atmosphere.jpg
//!
//!     PLANET_MAPS=<dir> cargo run --example make_planets_photo [name]
//!
//! (`--release` works too, but its full link-time optimisation can take a
//! very long time when the machine is short of memory; unoptimised builds
//! in seconds and renders in a few minutes.)
//!
//! Writes the same files as `make_planets` (which it replaces):
//! `assets/planets/<name>.jpg`, `sheet.jpg`, and the OCEAN WORLD's water
//! animation `ocean_water_<nn>.jpg` (sun glitter moving on the sea).

use image::{Rgb, RgbImage};

const W: usize = 3840;
const H: usize = 2160;
const HORIZON: f32 = 0.825;
pub const WATER_FRAMES: usize = 16;
const WATER_BAND_TOP: usize = (H as f32 * HORIZON) as usize + 8;
const WATER_FRAME_W: u32 = 2560;
/// Supersampling per axis for the ground.
const SS: usize = 2;

type C = [f32; 3];

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mix(a: C, b: C, t: f32) -> C {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
fn add(a: C, b: C, k: f32) -> C { [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k] }
fn mul(a: C, k: f32) -> C { [a[0] * k, a[1] * k, a[2] * k] }
fn mulc(a: C, b: C) -> C { [a[0] * b[0] / 255.0, a[1] * b[1] / 255.0, a[2] * b[2] / 255.0] }
fn luma(c: C) -> f32 { (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]) / 255.0 }
fn ramp(stops: &[C], t: f32) -> C {
    let t = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
    let i = (t.floor() as usize).min(stops.len() - 2);
    mix(stops[i], stops[i + 1], t - i as f32)
}
fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ seed.wrapping_mul(0xCB1A_B31F);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65535.0
}

// ── A map, with its mip chain ────────────────────────────────────────────────

struct Level { w: usize, h: usize, px: Vec<C> }
struct Tex { levels: Vec<Level> }

impl Tex {
    fn load(dir: &std::path::Path, file: &str) -> Tex {
        let p = dir.join(file);
        let img = image::open(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())).to_rgb8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let px = img.pixels().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
        let mut levels = vec![Level { w, h, px }];
        while levels.last().unwrap().w > 4 && levels.last().unwrap().h > 4 {
            let l = levels.last().unwrap();
            let (nw, nh) = (l.w / 2, l.h / 2);
            let mut px = Vec::with_capacity(nw * nh);
            for y in 0..nh { for x in 0..nw {
                let s = |dx: usize, dy: usize| l.px[(y * 2 + dy) * l.w + x * 2 + dx];
                let (a, b, c, d) = (s(0, 0), s(1, 0), s(0, 1), s(1, 1));
                px.push([(a[0] + b[0] + c[0] + d[0]) * 0.25, (a[1] + b[1] + c[1] + d[1]) * 0.25, (a[2] + b[2] + c[2] + d[2]) * 0.25]);
            }}
            levels.push(Level { w: nw, h: nh, px });
        }
        Tex { levels }
    }
    fn bilinear(&self, lv: usize, u: f32, v: f32) -> C {
        let l = &self.levels[lv.min(self.levels.len() - 1)];
        let s = (1usize << lv.min(self.levels.len() - 1)) as f32;
        let (x, y) = (u / s - 0.5, v / s - 0.5);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let a = mix(Self::texel(l, x0, y0), Self::texel(l, x0 + 1, y0), fx);
        let b = mix(Self::texel(l, x0, y0 + 1), Self::texel(l, x0 + 1, y0 + 1), fx);
        mix(a, b, fy)
    }
    /// At (u, v) in level-0 texels, `foot` texels across: trilinear.
    fn sample(&self, u: f32, v: f32, foot: f32) -> C {
        let lod = foot.max(1.0).log2().min((self.levels.len() - 1) as f32);
        let l0 = lod.floor() as usize;
        let a = self.bilinear(l0, u, v);
        if lod - (l0 as f32) < 0.01 { return a; }
        mix(a, self.bilinear(l0 + 1, u, v), lod - l0 as f32)
    }
}

// ── The camera, the air and the light ────────────────────────────────────────

struct Img { px: Vec<C> }
impl Img {
    fn get(&self, x: usize, y: usize) -> C { self.px[y * W + x] }
    fn set(&mut self, x: usize, y: usize, c: C) { self.px[y * W + x] = c; }
    fn over(&mut self, x: usize, y: usize, c: C, a: f32) {
        if x >= W || y >= H || a <= 0.0 { return; }
        let p = self.get(x, y);
        self.set(x, y, mix(p, c, a));
    }
    fn to_rgb(&self, rows: std::ops::Range<usize>) -> RgbImage {
        let mut out = RgbImage::new(W as u32, rows.len() as u32);
        for (oy, y) in rows.enumerate() { for x in 0..W {
            let p = self.get(x, y);
            let d = (hash(x as i32, y as i32, 777) - 0.5) * 1.6;
            out.put_pixel(x as u32, oy as u32, Rgb([(p[0] + d).round().clamp(0.0, 255.0) as u8,
                (p[1] + d).round().clamp(0.0, 255.0) as u8, (p[2] + d).round().clamp(0.0, 255.0) as u8]));
        }}
        out
    }
}

fn save_jpg(img: &RgbImage, path: &std::path::Path, q: u8) {
    let f = std::fs::File::create(path).expect("create");
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(f), q);
    enc.encode_image(img).expect("encode");
}

/// The photo's brightness at full size, smoothed (the GIF banded its glow).
fn photo_lum() -> Vec<f32> {
    let src = image::load_from_memory(include_bytes!("../assets/aurora_earth.gif")).expect("photo").to_rgba8();
    let big = image::imageops::resize(&src, W as u32, H as u32, image::imageops::FilterType::Lanczos3);
    let big = image::imageops::blur(&big, 26.0);
    big.pixels().map(|p| (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0).collect()
}

fn horizon_at(x: f32, curve: f32) -> f32 {
    let u = x / W as f32 * 2.0 - 1.0;
    H as f32 * HORIZON + curve * u * u
}

// ── The sphere ───────────────────────────────────────────────────────────────
//
// The planet is a unit sphere; the camera is `alt` above it, looking out at
// its limb with a horizontal field of view `hfov`, pitched so the limb meets
// the photo's horizon in the middle of the picture. Each column is then
// shifted up or down so the limb follows `horizon_at` (the gentle arc agreed
// for each world) instead of the real limb's deeper curve: a shift, never a
// stretch, so nothing on the ground is distorted.

type V3 = [f32; 3];
fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn scale(a: V3, k: f32) -> V3 { [a[0] * k, a[1] * k, a[2] * k] }
fn cross(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
fn sph(lat: f32, lon: f32) -> V3 { [lat.cos() * lon.sin(), lat.sin(), lat.cos() * lon.cos()] }

/// Where the camera is and which part of the map lies under it.
#[derive(Clone, Copy)]
struct View {
    /// Height above the surface, in planet radii.
    alt: f32,
    hfov_deg: f32,
    /// The map point under the camera (degrees), and the compass heading it
    /// looks along (0 north, 90 east).
    lat0: f32, lon0: f32, heading: f32,
}

struct Cam {
    f: f32,
    pitch: f32,
    o: V3,
    /// Per column: rows to move the traced picture by (see above).
    shift: Vec<f32>,
    /// Map-space axes of the camera's right, up and forward.
    right: V3, up: V3, fwd: V3,
}

impl Cam {
    fn new(v: View, curve: f32) -> Cam {
        let f = (W as f32 * 0.5) / (v.hfov_deg.to_radians() * 0.5).tan();
        let dip = (1.0 / (1.0 + v.alt)).acos();
        let hz0 = H as f32 * HORIZON;
        let pitch = dip - ((hz0 - H as f32 * 0.5) / f).atan();
        let (lat0, lon0, hd) = (v.lat0.to_radians(), v.lon0.to_radians(), v.heading.to_radians());
        let up = sph(lat0, lon0);
        let east = [lon0.cos(), 0.0, -lon0.sin()];
        let north = [-lat0.sin() * lon0.sin(), lat0.cos(), -lat0.sin() * lon0.cos()];
        let fwd = norm3(add(scale(north, hd.cos()), east, hd.sin()));
        let right = cross(up, fwd);
        let mut cam = Cam { f, pitch, o: [0.0, 1.0 + v.alt, 0.0], shift: vec![0.0; W], right, up, fwd };
        // Find the limb in each column, and how far to move it.
        for x in 0..W {
            let sx = x as f32 + 0.5;
            let (mut lo, mut hi) = (0.0f32, H as f32 * 3.0);
            for _ in 0..40 {
                let mid = 0.5 * (lo + hi);
                if cam.hit(sx, mid).is_some() { hi = mid } else { lo = mid }
            }
            cam.shift[x] = horizon_at(sx, curve) - hi;
        }
        cam
    }
    fn ray(&self, sx: f32, sy: f32) -> V3 {
        let d = norm3([sx - W as f32 * 0.5, -(sy - H as f32 * 0.5), self.f]);
        let (c, s) = (self.pitch.cos(), self.pitch.sin());
        [d[0], d[1] * c - d[2] * s, d[1] * s + d[2] * c]
    }
    /// (distance, ray) where the ray through (sx, sy) meets the sphere.
    fn hit(&self, sx: f32, sy: f32) -> Option<(f32, V3)> {
        let d = self.ray(sx, sy);
        let b = dot(self.o, d);
        let c = dot(self.o, self.o) - 1.0;
        let disc = b * b - c;
        if disc <= 0.0 { return None; }
        let t = -b - disc.sqrt();
        (t > 0.0).then_some((t, d))
    }
    /// World vector to map space.
    fn to_map(&self, v: V3) -> V3 { add(add(scale(self.right, v[0]), self.up, v[1]), self.fwd, v[2]) }
    /// Map vector to world space.
    fn to_world(&self, m: V3) -> V3 { [dot(m, self.right), dot(m, self.up), dot(m, self.fwd)] }
}

/// What a ray found on the surface.
struct Hit {
    /// Map position, as fractions (u 0..1 west to east, v 0..1 north to south).
    u: f32, v: f32,
    /// Size of this pixel on the surface, in planet radii (across, along).
    foot: f32,
    n: V3,
    east: V3, north: V3,
    view: V3,
    /// Cosine of the angle the ray meets the ground at.
    mu: f32,
}

impl Hit {
    fn at(cam: &Cam, t: f32, d: V3) -> Hit {
        let p = add(cam.o, d, t);
        let n = norm3(p);
        let m = cam.to_map(n);
        let lat = m[1].clamp(-1.0, 1.0).asin();
        let lon = m[0].atan2(m[2]);
        let east = cam.to_world([lon.cos(), 0.0, -lon.sin()]);
        let north = cam.to_world([-lat.sin() * lon.sin(), lat.cos(), -lat.sin() * lon.cos()]);
        let mu = (-dot(n, d)).max(0.0);
        // Across, a pixel is t/f; along the view, stretched by 1/mu. The
        // geometric mean keeps the near ground sharp and the far ground calm.
        let across = t / cam.f;
        let foot = (across * across / mu.max(0.02)).sqrt();
        Hit { u: lon / std::f32::consts::TAU + 0.5, v: 0.5 - lat / std::f32::consts::PI,
              foot, n, east, north, view: d, mu }
    }
}

impl Tex {
    /// The map at a hit: colour, with fine detail from the map's own finer
    /// structure where the camera is close enough to want more than it has.
    fn at(&self, h: &Hit, detail: f32) -> C {
        let (tw, th) = (self.levels[0].w as f32, self.levels[0].h as f32);
        let per_r = tw / std::f32::consts::TAU;
        let foot = h.foot * per_r;
        let (u, v) = (h.u * tw, h.v * th);
        let c = self.sample(u, v, foot);
        if detail <= 0.0 || foot >= 1.0 { return c; }
        // How far below a map pixel this screen pixel is: fade the detail in.
        let want = smooth(1.0, 0.25, foot);
        let k = 7.0;
        // From the map's middle latitudes only, mirrored to stay there: run
        // off the map's edge and the poles' flat ice came in as dark bands.
        let band = th * 0.4;
        let p = (v * k + 911.0).rem_euclid(2.0 * band);
        let vd = th * 0.3 + if p < band { p } else { 2.0 * band - p };
        let ud = u * k + 1733.0;
        let fine = self.sample(ud, vd, foot * k);
        let broad = self.sample(ud, vd, (foot * k * 6.0).max(6.0));
        add(c, sub(fine, broad), detail * want)
    }
    /// The map's average brightness and its spread (from a small mip).
    fn stats(&self) -> (f32, f32) {
        let l = &self.levels[(self.levels.len() - 1).min(5)];
        let v: Vec<f32> = l.px.iter().map(|&c| luma(c)).collect();
        let m = v.iter().sum::<f32>() / v.len() as f32;
        let sd = (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / v.len() as f32).sqrt();
        (m, sd.max(0.01))
    }
    /// Brightness at a hit, centred on the map's average: 0.5 is average,
    /// `spread` standard deviations reach 0 and 1.
    fn norm_luma(&self, c: C, stats: (f32, f32), spread: f32) -> f32 {
        (0.5 + (luma(c) - stats.0) / (stats.1 * spread * 2.0)).clamp(0.0, 1.0)
    }
    /// The map's brightness slope at a hit (for relief), per planet radius.
    fn slope(&self, h: &Hit) -> (f32, f32) {
        let (tw, th) = (self.levels[0].w as f32, self.levels[0].h as f32);
        let per_r = tw / std::f32::consts::TAU;
        let foot = (h.foot * per_r).max(1.0);
        let (u, v) = (h.u * tw, h.v * th);
        let l = |du: f32, dv: f32| luma(self.sample(u + du, v + dv, foot));
        let e = foot;
        ((l(e, 0.0) - l(-e, 0.0)) / (2.0 * e) * per_r, (l(0.0, -e) - l(0.0, e)) / (2.0 * e) * per_r)
    }
    fn texel(l: &Level, x: i64, y: i64) -> C {
        // Wraps east-west (a whole planet); clamps at the poles.
        let xx = x.rem_euclid(l.w as i64) as usize;
        let yy = y.clamp(0, l.h as i64 - 1) as usize;
        l.px[yy * l.w + xx]
    }
}

/// The surface normal with relief from a map's brightness (`k` sets how high
/// bright ground stands).
fn relief(h: &Hit, t: &Tex, k: f32) -> V3 {
    if k <= 0.0 { return h.n; }
    let (sx, sy) = t.slope(h);
    // Slopes are per radius; relief is a tiny fraction of one.
    let k = k * 0.0006;
    norm3(sub(sub(h.n, scale(h.east, sx * k)), scale(h.north, sy * k)))
}

/// Every world is laid this way now (the gas giant first), so they all share
/// its gentle curve; each `Bands` spans about 70 degrees, so they share its
/// scale too.
///
/// A banded world (the gas giant): its belts are latitude lines, which on
/// any real view of a sphere bow against a straightened horizon (a smile at
/// both edges). So distance into the picture is laid along latitude instead
/// (from `lat_near` at the picture's bottom to `lat_far` at the limb), and
/// across it along longitude round `lon0`, at the scale the sphere's own
/// perspective gives: the belts lie level, receding as the real view does,
/// and the world's `curve` bends the whole of it, belts and all, gently.
#[derive(Clone, Copy)]
struct Bands { lat_near: f32, lat_far: f32, lon0: f32 }

impl Bands {
    /// The ground under the middle column's ray (`t`, `d`), moved out to
    /// screen column `sx`, with its map position by band.
    fn hit(&self, cam: &Cam, t: f32, d: V3, sx: f32) -> Hit {
        let mut h = Hit::at(cam, t, d);
        let p = add(cam.o, d, t);
        let reach = (p[1] / dot(p, p).sqrt()).clamp(-1.0, 1.0).acos();
        let limb = (1.0 / cam.o[1]).acos();
        // Map radians per sphere radian, along and across alike.
        let k = (self.lat_far - self.lat_near).abs().to_radians() / limb;
        let lat = self.lat_near.to_radians() + (self.lat_far - self.lat_near).to_radians() * (reach / limb);
        let phi = ((sx - W as f32 * 0.5) / cam.f).atan();
        let lon = self.lon0.to_radians() + k * reach.sin() * phi / lat.cos().max(0.2);
        h.u = (lon / std::f32::consts::TAU + 0.5).rem_euclid(1.0);
        h.v = 0.5 - lat / std::f32::consts::PI;
        h.foot *= k;
        // Light and relief as on a level band: the row's own normal, its
        // tangents east (across) and north (into the picture).
        let east = norm3(sub([1.0, 0.0, 0.0], scale(h.n, h.n[0])));
        h.east = east;
        h.north = cross(h.n, east);
        h
    }
}

fn sun_dir() -> V3 { norm3([0.30, 0.42, 0.86]) }

struct World {
    air: [C; 4],
    haze: C,
    haze_k: f32,
    sun: C,
    sky_light: C,
    curve: f32,
    view: View,
    /// Lay the map in bands (see `Bands`) instead of on the sphere as it is.
    bands: Option<Bands>,
}

fn light(w: &World, albedo: C, n: V3, h: &Hit, spec: f32, shine: f32) -> C {
    let s = sun_dir();
    let lambert = dot(n, s).max(0.0);
    let diffuse = (lambert * 0.85 + 0.15 * (dot(n, s) * 0.5 + 0.5)).max(0.0);
    let mut c = add(mul(mulc(albedo, w.sun), diffuse * 1.25), mulc(albedo, w.sky_light), 0.22);
    if spec > 0.0 {
        let d = dot(h.view, n) * 2.0;
        let r = norm3(sub(h.view, scale(n, d)));
        c = add(c, w.sun, dot(r, s).max(0.0).powf(shine) * spec);
    }
    c
}

/// The air between the camera and the ground: thick at the grazing limb.
fn aerial(w: &World, c: C, h: &Hit) -> C {
    let airmass = 1.0 / (h.mu + 0.035);
    let fog = 1.0 - (-w.haze_k * airmass).exp();
    mix(c, w.haze, fog)
}

fn par_rows<T: Send>(rows: &[usize], f: &(dyn Fn(usize) -> T + Sync)) -> Vec<(usize, T)> {
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    let chunks: Vec<&[usize]> = rows.chunks((rows.len() + threads - 1) / threads).collect();
    std::thread::scope(|sc| {
        let hs: Vec<_> = chunks.iter().map(|chunk| sc.spawn(move || chunk.iter().map(|&y| (y, f(y))).collect::<Vec<_>>())).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

type Ground<'a> = dyn Fn(&Hit) -> C + Sync + 'a;

/// One screen pixel of ground, supersampled, or None above the limb.
fn ground_pixel(w: &World, cam: &Cam, x: usize, y: usize, ground: &Ground) -> Option<C> {
    let mut acc = [0.0; 3];
    let mut n = 0;
    for j in 0..SS { for i in 0..SS {
        let sx = x as f32 + (i as f32 + 0.5) / SS as f32;
        let fy = y as f32 + (j as f32 + 0.5) / SS as f32;
        let found = if let Some(b) = w.bands {
            // Each row is read from the middle column's ray (its distance,
            // light and haze), lowered by the curve.
            let fyc = fy - (horizon_at(sx, w.curve) - H as f32 * HORIZON);
            cam.hit(W as f32 * 0.5, fyc - cam.shift[W / 2]).map(|(t, d)| b.hit(cam, t, d, sx))
        } else {
            cam.hit(sx, fy - cam.shift[x]).map(|(t, d)| Hit::at(cam, t, d))
        };
        if let Some(mut h) = found {
            h.foot /= SS as f32;
            acc = add(acc, aerial(w, ground(&h), &h), 1.0);
            n += 1;
        }
    }}
    (n > 0).then(|| mul(acc, 1.0 / n as f32))
}

fn render(w: &World, lum: &[f32], ground: &Ground) -> Img {
    let cam = Cam::new(w.view, if w.bands.is_some() { 0.0 } else { w.curve });
    // The air: the photo's glow, bent down with the limb near it, so the
    // horizon's glow hugs the planet's curve instead of running straight.
    let hz0 = H as f32 * HORIZON;
    let mut img = Img { px: (0..W * H).map(|i| {
        let (x, y) = (i % W, i / W);
        let off = (horizon_at(x as f32 + 0.5, w.curve) - hz0) * smooth(hz0 * 0.35, hz0, y as f32);
        let yy = ((y as f32 - off).round().clamp(0.0, (H - 1) as f32)) as usize;
        ramp(&w.air, lum[yy * W + x])
    }).collect() };
    let top = (H as f32 * HORIZON - 12.0) as usize;
    let rows: Vec<usize> = (top..H).collect();
    for (y, row) in par_rows(&rows, &|y| (0..W).map(|x| ground_pixel(w, &cam, x, y, ground)).collect::<Vec<_>>()) {
        for (x, c) in row.into_iter().enumerate() {
            let Some(c) = c else { continue };
            let hzx = horizon_at(x as f32 + 0.5, w.curve);
            // Into the photo's glowing air across the limb.
            let a = smooth(hzx - 6.0, hzx + 8.0, y as f32);
            let p = img.get(x, y);
            img.set(x, y, mix(p, c, a));
        }
    }
    let foot_bottom = cam.hit(W as f32 * 0.5, H as f32 - 1.0 - cam.shift[W / 2]).map(|(t, d)| Hit::at(&cam, t, d).foot);
    if let Some(f) = foot_bottom {
        println!("  bottom: {:.2} map px per screen px (8K map)", f * 8192.0 / std::f32::consts::TAU);
    }
    img
}

/// Stretch a colour's contrast about mid-grey.
fn grade(c: C, contrast: f32) -> C {
    [128.0 + (c[0] - 128.0) * contrast, 128.0 + (c[1] - 128.0) * contrast, 128.0 + (c[2] - 128.0) * contrast]
}

const ALT: f32 = 0.6;
const HFOV: f32 = 80.0;

// ── The worlds ───────────────────────────────────────────────────────────────

struct Maps { jupiter: Tex, mars: Tex, earth: Tex, clouds: Tex, venus: Tex }

fn gas_giant(m: &Maps, lum: &[f32]) -> Img {
    let w = World { air: [[0.0; 3], [104.0, 66.0, 38.0], [212.0, 168.0, 118.0], [255.0, 238.0, 204.0]],
        haze: [214.0, 172.0, 124.0], haze_k: 0.03, sun: [255.0, 236.0, 206.0], sky_light: [200.0, 160.0, 120.0], curve: 45.0, bands: Some(Bands { lat_near: 29.4, lat_far: -40.0, lon0: -49.5 }),
        // Laid in bands (see `Bands`): the picture's bottom row is about
        // half way to the limb, so it shows ~6 degrees south there, out
        // across the southern belts to 40 south at the limb; the Great Red
        // Spot (18 south, 49.5 west on this map) centred in the middle distance. The view's own place on the map is unused.
        view: View { alt: ALT, hfov_deg: HFOV, lat0: 0.0, lon0: 0.0, heading: 180.0 } };
    let mut img = render(&w, lum, &|h| {
        let c = grade(m.jupiter.at(h, 0.9), 1.35);
        light(&w, c, relief(h, &m.jupiter, 0.4), h, 0.0, 1.0)
    });
    // The ring, edge-on: an arc rising out of the horizon, ringlets and a gap.
    let hz = H as f32 * HORIZON;
    for x in 0..W {
        let u = x as f32 / W as f32;
        let centre = hz + 60.0 - 0.32 * H as f32 * (1.0 - ((u - 0.80) / 0.95).powi(2));
        let thick = 24.0 + 44.0 * u;
        for y in ((centre - thick * 1.2).max(0.0) as usize)..((centre + thick * 1.2) as usize).min(hz as usize) {
            let t = (y as f32 - centre) / thick;
            if t.abs() > 1.0 { continue; }
            let ringlets = 0.6 + 0.4 * ((t * 47.0).sin() * 0.5 + (t * 13.0 + 1.0).cos() * 0.5);
            let gap = 1.0 - smooth(0.05, 0.0, (t - 0.25).abs()) * 0.92;
            let edge = smooth(1.0, 0.8, t.abs());
            img.over(x, y, mix([196.0, 168.0, 128.0], [255.0, 242.0, 214.0], 1.0 - t.abs()), edge * gap * ringlets * 0.8);
        }
    }
    img
}

fn ice(m: &Maps, lum: &[f32]) -> Img {
    let w = World { air: [[0.0; 3], [26.0, 72.0, 112.0], [128.0, 196.0, 232.0], [232.0, 248.0, 255.0]],
        haze: [176.0, 214.0, 238.0], haze_k: 0.05, sun: [255.0, 250.0, 240.0], sky_light: [150.0, 190.0, 235.0], curve: 45.0, bands: Some(Bands { lat_near: 20.0, lat_far: -50.0, lon0: -20.0 }),
        view: View { alt: ALT, hfov_deg: HFOV, lat0: -30.0, lon0: -20.0, heading: 200.0 } };
    // Real cloud structure, frozen: white ice sheets where Earth's clouds
    // are, blue sea ice and fractures between them.
    render(&w, lum, &|h| {
        let c = m.clouds.at(h, 1.0);
        let k = smooth(0.06, 0.9, luma(c));
        let albedo = ramp(&[[30.0, 66.0, 100.0], [90.0, 142.0, 180.0], [192.0, 220.0, 238.0], [246.0, 250.0, 255.0]], k);
        light(&w, albedo, relief(h, &m.clouds, 0.9), h, 0.45 * k, 60.0)
    })
}

fn ocean_world() -> World {
    World { air: [[0.0; 3], [14.0, 44.0, 116.0], [70.0, 140.0, 218.0], [200.0, 228.0, 255.0]],
        haze: [120.0, 170.0, 225.0], haze_k: 0.045, sun: [255.0, 244.0, 222.0], sky_light: [120.0, 170.0, 230.0], curve: 45.0, bands: Some(Bands { lat_near: 25.0, lat_far: -45.0, lon0: -150.0 }),
        // Over the open Pacific, looking west.
        view: View { alt: ALT, hfov_deg: HFOV, lat0: 5.0, lon0: -150.0, heading: 260.0 } }
}

fn ocean_pixel(w: &World, m: &Maps, h: &Hit, t: f32) -> C {
    let c = m.earth.at(h, 0.6);
    let water = smooth(0.02, 0.10, c[2] / 255.0 - c[0] / 255.0) * smooth(0.45, 0.25, luma(c));
    // The swell: two wave trains on the open sea, looping once per t 0..1.
    let ph = t * std::f32::consts::TAU;
    let (ex, ny) = (h.u * 4000.0, h.v * 2000.0);
    let fine = smooth(0.003, 0.0004, h.foot);
    let gx = ((ex * 1.0 + ny * 0.4 + ph).cos() * 0.6 - (ex * -0.5 + ny * 1.1 - ph).cos() * 0.25) * 0.10 * fine;
    let gy = ((ex * 1.0 + ny * 0.4 + ph).cos() * 0.24 + (ex * -0.5 + ny * 1.1 - ph).cos() * 0.55) * 0.10 * fine;
    let wn = norm3(sub(sub(h.n, scale(h.east, gx)), scale(h.north, gy)));
    let n = if water > 0.5 { wn } else { relief(h, &m.earth, 0.6) };
    let mut col = light(w, grade(c, 1.08), n, h, 0.9 * water, 160.0);
    // Earth's real clouds over it, with their shadows a little sunward.
    let cl = luma(m.clouds.at(h, 0.6));
    let cover = smooth(0.10, 0.85, cl);
    let mut hs = Hit { u: h.u - 0.0006, v: h.v + 0.0004, ..*h };
    hs.foot = h.foot;
    let shadow = smooth(0.10, 0.85, luma(m.clouds.at(&hs, 0.0)));
    col = mul(col, 1.0 - 0.32 * shadow);
    let white = light(w, [238.0, 241.0, 246.0], relief(h, &m.clouds, 0.5), h, 0.0, 1.0);
    mix(col, white, cover)
}

fn ocean(m: &Maps, lum: &[f32]) -> Img {
    let w = ocean_world();
    render(&w, lum, &|h| ocean_pixel(&w, m, h, 0.0))
}

fn ocean_frames(m: &Maps, dir: &std::path::Path) {
    let w = ocean_world();
    let cam = Cam::new(w.view, if w.bands.is_some() { 0.0 } else { w.curve });
    let rows: Vec<usize> = (WATER_BAND_TOP..H).collect();
    let fh = (WATER_FRAME_W as f32 * rows.len() as f32 / W as f32).round() as u32;
    for f in 0..WATER_FRAMES {
        let t = f as f32 / WATER_FRAMES as f32;
        let mut band = RgbImage::new(W as u32, rows.len() as u32);
        let g = |h: &Hit| ocean_pixel(&w, m, h, t);
        for (y, row) in par_rows(&rows, &|y| (0..W).map(|x| ground_pixel(&w, &cam, x, y, &g).unwrap_or(w.haze)).collect::<Vec<C>>()) {
            for (x, c) in row.into_iter().enumerate() {
                band.put_pixel(x as u32, (y - WATER_BAND_TOP) as u32, Rgb([c[0].clamp(0.0, 255.0) as u8, c[1].clamp(0.0, 255.0) as u8, c[2].clamp(0.0, 255.0) as u8]));
            }
        }
        let small = image::imageops::resize(&band, WATER_FRAME_W, fh, image::imageops::FilterType::Lanczos3);
        save_jpg(&small, &dir.join(format!("ocean_water_{f:02}.jpg")), 88);
    }
    println!("ocean_water_00..{:02}.jpg  ({WATER_FRAME_W}x{fh}, from row {WATER_BAND_TOP})", WATER_FRAMES - 1);
}

fn toxic(m: &Maps, lum: &[f32]) -> Img {
    let w = World { air: [[0.0; 3], [44.0, 60.0, 8.0], [148.0, 172.0, 42.0], [226.0, 238.0, 146.0]],
        haze: [168.0, 186.0, 82.0], haze_k: 0.035, sun: [240.0, 250.0, 190.0], sky_light: [160.0, 180.0, 90.0], curve: 45.0, bands: Some(Bands { lat_near: 35.0, lat_far: -35.0, lon0: 60.0 }),
        view: View { alt: ALT, hfov_deg: HFOV, lat0: 10.0, lon0: 60.0, heading: 100.0 } };
    // Venus's cloud deck, soured green.
    let st = m.venus.stats();
    render(&w, lum, &|h| {
        let k = m.venus.norm_luma(m.venus.at(h, 0.35), st, 2.2);
        let albedo = ramp(&[[64.0, 76.0, 16.0], [140.0, 162.0, 40.0], [204.0, 218.0, 92.0], [240.0, 244.0, 170.0]], k);
        light(&w, albedo, relief(h, &m.venus, 1.2), h, 0.0, 1.0)
    })
}

fn desert(m: &Maps, lum: &[f32]) -> Img {
    let w = World { air: [[0.0; 3], [92.0, 38.0, 18.0], [214.0, 132.0, 82.0], [255.0, 216.0, 172.0]],
        haze: [218.0, 150.0, 100.0], haze_k: 0.06, sun: [255.0, 236.0, 206.0], sky_light: [210.0, 150.0, 120.0], curve: 45.0, bands: Some(Bands { lat_near: 15.0, lat_far: -55.0, lon0: -70.0 }),
        // Mars: over the cratered south, looking out to Valles Marineris.
        view: View { alt: ALT, hfov_deg: HFOV, lat0: -30.0, lon0: -40.0, heading: 340.0 } };
    render(&w, lum, &|h| {
        let c = grade(m.mars.at(h, 1.0), 1.25);
        light(&w, c, relief(h, &m.mars, 1.6), h, 0.0, 1.0)
    })
}

fn violet_storm(m: &Maps, lum: &[f32]) -> Img {
    let w = World { air: [[0.0; 3], [44.0, 14.0, 86.0], [130.0, 70.0, 210.0], [232.0, 202.0, 255.0]],
        haze: [150.0, 110.0, 214.0], haze_k: 0.035, sun: [240.0, 220.0, 255.0], sky_light: [140.0, 100.0, 210.0], curve: 45.0, bands: Some(Bands { lat_near: 72.0, lat_far: 2.0, lon0: -120.0 }),
        // Jupiter's stormy northern belts, turned violet.
        view: View { alt: ALT, hfov_deg: HFOV, lat0: 20.0, lon0: -120.0, heading: 20.0 } };
    let st = m.jupiter.stats();
    render(&w, lum, &|h| {
        let k = m.jupiter.norm_luma(m.jupiter.at(h, 0.9), st, 2.0);
        let albedo = ramp(&[[36.0, 12.0, 72.0], [100.0, 50.0, 166.0], [176.0, 126.0, 232.0], [242.0, 222.0, 255.0]], k);
        light(&w, albedo, relief(h, &m.jupiter, 0.4), h, 0.0, 1.0)
    })
}

fn main() {
    let maps_dir = std::path::PathBuf::from(std::env::var("PLANET_MAPS").expect("set PLANET_MAPS to the folder of maps (see the top of this file)"));
    let t = std::time::Instant::now();
    let m = Maps {
        jupiter: Tex::load(&maps_dir, "8k_jupiter.jpg"),
        mars: Tex::load(&maps_dir, "8k_mars.jpg"),
        earth: Tex::load(&maps_dir, "8k_earth_daymap.jpg"),
        clouds: Tex::load(&maps_dir, "8k_earth_clouds.jpg"),
        venus: Tex::load(&maps_dir, "4k_venus_atmosphere.jpg"),
    };
    println!("maps loaded in {:.1}s", t.elapsed().as_secs_f32());
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/planets");
    std::fs::create_dir_all(&dir).expect("dir");
    let lum = photo_lum();
    let worlds: [(&str, fn(&Maps, &[f32]) -> Img); 6] = [
        ("gas_giant", gas_giant), ("ice", ice), ("ocean", ocean),
        ("toxic", toxic), ("desert", desert), ("violet_storm", violet_storm),
    ];
    let only = std::env::args().nth(1);
    let out_dir = std::env::var("PLANET_OUT").map(std::path::PathBuf::from).unwrap_or(dir.clone());
    std::fs::create_dir_all(&out_dir).expect("out dir");
    let mut made = Vec::new();
    for (name, f) in worlds {
        if only.as_deref().is_some_and(|o| o != name) { continue; }
        let t = std::time::Instant::now();
        let img = f(&m, &lum);
        let path = out_dir.join(format!("{name}.jpg"));
        save_jpg(&img.to_rgb(0..H), &path, 92);
        println!("{}  {:.1}s  {} KB", path.display(), t.elapsed().as_secs_f32(), std::fs::metadata(&path).map(|m| m.len() / 1024).unwrap_or(0));
        made.push(path);
    }
    if only.as_deref().map_or(true, |o| o == "ocean") && std::env::var("PLANET_NO_FRAMES").is_err() { ocean_frames(&m, &out_dir); }
    let (cw, ch) = (960u32, (960.0 * 0.45 * H as f32 / W as f32) as u32);
    let rows = (made.len() as u32 + 1) / 2;
    let mut sheet = RgbImage::from_pixel(cw * 2 + 24, (ch + 8) * rows + 8, Rgb([30, 30, 36]));
    for (k, p) in made.iter().enumerate() {
        let img = image::open(p).expect("open").to_rgb8();
        let crop = image::imageops::crop_imm(&img, 0, (H as f32 * 0.55) as u32, W as u32, (H as f32 * 0.45) as u32).to_image();
        let small = image::imageops::resize(&crop, cw, ch, image::imageops::FilterType::Triangle);
        image::imageops::overlay(&mut sheet, &small, (8 + (k as u32 % 2) * (cw + 8)) as i64, (8 + (k as u32 / 2) * (ch + 8)) as i64);
    }
    sheet.save(out_dir.join("sheet.jpg")).expect("sheet");
}
