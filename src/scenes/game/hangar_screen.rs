//! The station's command screens: what the big display on every bulkhead
//! bay shows, as a short loop of frames.
//!
//! The screen used to be painted into the station's back layer, which is
//! built at about a quarter of world resolution, so its thin lines ran
//! together; its schematic, radar and status bars also overlapped. It is
//! now drawn here, sharp, on its own object riding on the screen (see
//! `hangar::tick_screens`), and it moves. Three panels that never touch:
//!   * left: station status — readout bars that rise and settle, and a
//!     small bar chart;
//!   * middle: the planet below as a turning wireframe globe, a ship on
//!     its orbit, target brackets round it;
//!   * right: a radar sweeping over contacts.
//! All glowing cyan over dark glass, with bloom and scanlines.

use std::sync::{Arc, OnceLock};

/// Frame size (half the screen's world size: one pixel per screen pixel at
/// 1080p) and how many frames in the loop.
pub const FW: u32 = 412;
pub const FH: u32 = 267;
pub const FRAMES: usize = 24;
/// Game ticks per frame (24 frames: a loop every 3.2 s).
pub const TICKS_PER_FRAME: u64 = 8;

const CYAN: [f32; 3] = [90.0, 220.0, 255.0];
const AMBER: [f32; 3] = [255.0, 176.0, 70.0];
const ROSE: [f32; 3] = [255.0, 90.0, 120.0];
const GLASS: [f32; 3] = [5.0, 14.0, 22.0];
const TAU: f32 = std::f32::consts::TAU;

struct Buf { w: usize, h: usize, px: Vec<[f32; 3]> }

impl Buf {
    fn add(&mut self, x: i32, y: i32, c: [f32; 3], k: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || k <= 0.0 { return; }
        let p = &mut self.px[y as usize * self.w + x as usize];
        for i in 0..3 { p[i] += c[i] * k; }
    }
    /// A soft dot (anti-aliased), radius `r` px.
    fn dot(&mut self, x: f32, y: f32, r: f32, c: [f32; 3], k: f32) {
        let rr = r + 1.0;
        for yy in (y - rr).floor() as i32..=(y + rr).ceil() as i32 {
            for xx in (x - rr).floor() as i32..=(x + rr).ceil() as i32 {
                let d = ((xx as f32 + 0.5 - x).powi(2) + (yy as f32 + 0.5 - y).powi(2)).sqrt();
                self.add(xx, yy, c, k * (r + 0.5 - d).clamp(0.0, 1.0));
            }
        }
    }
    /// A 1px anti-aliased line.
    fn line(&mut self, a: (f32, f32), b: (f32, f32), c: [f32; 3], k: f32) {
        let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()) * 2.0).ceil().max(1.0) as i32;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            self.dot(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, 0.45, c, k * 0.5);
        }
    }
    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [f32; 3], k: f32) {
        for y in y0.floor() as i32..y1.ceil() as i32 {
            for x in x0.floor() as i32..x1.ceil() as i32 { self.add(x, y, c, k); }
        }
    }
    fn frame(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [f32; 3], k: f32) {
        self.line((x0, y0), (x1, y0), c, k);
        self.line((x1, y0), (x1, y1), c, k);
        self.line((x1, y1), (x0, y1), c, k);
        self.line((x0, y1), (x0, y0), c, k);
    }
}

fn hash(i: i32, salt: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9E37_79B1) ^ salt.wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.0
}

/// A label: a row of little glyph-like blocks (reads as text at a glance).
fn label(b: &mut Buf, x: f32, y: f32, n: i32, seed: u32, c: [f32; 3], k: f32) {
    let mut cx = x;
    for i in 0..n {
        let w = 2.0 + (hash(i, seed) * 3.0).floor();
        if hash(i, seed + 7) > 0.18 { b.rect(cx, y, cx + w, y + 4.0, c, k); }
        cx += w + 1.5;
    }
}

/// Corner brackets round a box.
fn brackets(b: &mut Buf, x0: f32, y0: f32, x1: f32, y1: f32, len: f32, c: [f32; 3], k: f32) {
    for (x, y, sx, sy) in [(x0, y0, 1.0, 1.0), (x1, y0, -1.0, 1.0), (x0, y1, 1.0, -1.0), (x1, y1, -1.0, -1.0)] {
        b.line((x, y), (x + len * sx, y), c, k);
        b.line((x, y), (x, y + len * sy), c, k);
    }
}

fn draw(t: f32) -> image::RgbaImage {
    let (w, h) = (FW as usize, FH as usize);
    let mut b = Buf { w, h, px: vec![[0.0; 3]; w * h] };
    let ph = t * TAU;

    // ── Header: a segmented strip, a live light ──
    for i in 0..18 {
        let x = 14.0 + i as f32 * 12.0;
        let on = ((t * 18.0).floor() as i32 - i).rem_euclid(18) < 3;
        b.rect(x, 9.0, x + 9.0, 12.0, CYAN, if on { 0.9 } else { 0.25 });
    }
    let live = 0.5 + 0.5 * (ph * 2.0).cos();
    b.dot(392.0, 10.5, 3.0, ROSE, 0.6 + 0.6 * live);
    b.line((10.0, 20.0), (402.0, 20.0), CYAN, 0.35);

    // ── Left: status ──
    let (lx0, lx1) = (14.0, 118.0);
    label(&mut b, lx0, 28.0, 8, 11, CYAN, 0.7);
    for r in 0..6 {
        let y = 42.0 + r as f32 * 22.0;
        label(&mut b, lx0, y, 4, 20 + r as u32, CYAN, 0.45);
        let base = 0.35 + 0.5 * hash(r, 40);
        let fill = (base + 0.12 * (ph * (1 + r % 2) as f32 + r as f32).sin()).clamp(0.05, 1.0);
        let (bx0, bx1) = (lx0, lx1);
        b.frame(bx0, y + 8.0, bx1, y + 14.0, CYAN, 0.3);
        let col = if fill > 0.78 { AMBER } else { CYAN };
        b.rect(bx0 + 1.5, y + 9.5, bx0 + 1.5 + (bx1 - bx0 - 3.0) * fill, y + 12.5, col, 0.85);
    }
    // A small bar chart, its bars breathing.
    let (cy0, cy1) = (184.0, 250.0);
    b.line((lx0, cy1), (lx1, cy1), CYAN, 0.5);
    for i in 0..9 {
        let x = lx0 + 4.0 + i as f32 * 11.4;
        let hgt = (0.25 + 0.6 * hash(i, 60) + 0.15 * (ph + i as f32 * 0.7).sin()).clamp(0.08, 1.0) * (cy1 - cy0);
        b.rect(x, cy1 - hgt, x + 7.0, cy1 - 1.0, CYAN, 0.55);
        b.rect(x, cy1 - hgt, x + 7.0, cy1 - hgt + 1.5, CYAN, 0.9);
    }

    // ── Dividers ──
    for x in [128.0, 288.0] { b.line((x, 28.0), (x, 254.0), CYAN, 0.28); }

    // ── Middle: the planet, turning, a ship on its orbit ──
    let (gx, gy, gr) = (208.0, 140.0, 48.0);
    let tilt: f32 = 0.38;
    let spin = t * TAU / 12.0; // one meridian's spacing per loop: seamless
    let rot = |x: f32, y: f32, z: f32| -> (f32, f32, f32) {
        // Undo the axis tilt (about x), then the spin (about y).
        let (y2, z2) = (y * tilt.cos() + z * tilt.sin(), -y * tilt.sin() + z * tilt.cos());
        let (x3, z3) = (x * spin.cos() - z2 * spin.sin(), x * spin.sin() + z2 * spin.cos());
        (x3, y2, z3)
    };
    let grid = |x: f32, y: f32, z: f32| -> f32 {
        let (x, y, z) = rot(x, y, z);
        let lat = y.clamp(-1.0, 1.0).asin();
        let lon = x.atan2(z);
        let step = TAU / 12.0;
        let dlat = ((lat / step).round() * step - lat).abs();
        let dlon = ((lon / step).round() * step - lon).abs() * lat.cos();
        let px = 1.0 / gr;
        (1.0 - dlat.min(dlon) / (px * 1.1)).clamp(0.0, 1.0)
    };
    for py in (gy - gr - 2.0) as i32..=(gy + gr + 2.0) as i32 {
        for pxx in (gx - gr - 2.0) as i32..=(gx + gr + 2.0) as i32 {
            let (nx, ny) = ((pxx as f32 + 0.5 - gx) / gr, (py as f32 + 0.5 - gy) / gr);
            let rr = nx * nx + ny * ny;
            let edge = (1.0 - rr.sqrt()) * gr;
            if edge < -1.0 { continue; }
            let nz = (1.0 - rr).max(0.0).sqrt();
            // Lit face and limb.
            let a = edge.clamp(0.0, 1.0);
            b.add(pxx, py, CYAN, a * (0.06 + 0.10 * (nx * -0.5 + ny * -0.6 + nz).max(0.0)));
            b.add(pxx, py, CYAN, (1.0 - edge.abs()).max(0.0) * 0.9);
            if rr <= 1.0 {
                b.add(pxx, py, CYAN, grid(nx, -ny, nz) * 0.75 * a);
                b.add(pxx, py, CYAN, grid(nx, -ny, -nz) * 0.18 * a);
            }
        }
    }
    // The orbit: an ellipse round the globe, the far side behind it.
    // Kept inside the middle panel (its dividers at 128 and 288, the
    // brackets at 74 either side): it used to run across both.
    let (orx, ory, orot): (f32, f32, f32) = (64.0, 17.0, -0.18);
    let opos = |a: f32| -> (f32, f32, bool) {
        let (ex, ey) = (a.cos() * orx, a.sin() * ory);
        (gx + ex * orot.cos() - ey * orot.sin(), gy + ex * orot.sin() + ey * orot.cos(), a.sin() < 0.0)
    };
    for i in 0..360 {
        let (x, y, far) = opos(i as f32 / 360.0 * TAU);
        let hidden = far && ((x - gx).powi(2) + (y - gy).powi(2)) < gr * gr;
        if !hidden { b.dot(x, y, 0.5, CYAN, if far { 0.22 } else { 0.4 }); }
    }
    let sa = ph;
    for k in 0..14 {
        let (x, y, far) = opos(sa - k as f32 * 0.035);
        let hidden = far && ((x - gx).powi(2) + (y - gy).powi(2)) < gr * gr;
        if !hidden { b.dot(x, y, if k == 0 { 2.4 } else { 1.0 }, if k == 0 { AMBER } else { CYAN }, if k == 0 { 1.6 } else { 0.5 * (1.0 - k as f32 / 14.0) }); }
    }
    brackets(&mut b, gx - 72.0, gy - 72.0, gx + 72.0, gy + 72.0, 10.0, CYAN, 0.7);

    // ── Right: radar, waveform, lights ──
    let (rx, ry, rr) = (350.0, 140.0, 52.0);
    let sweep = ph;
    for py in (ry - rr - 2.0) as i32..=(ry + rr + 2.0) as i32 {
        for pxx in (rx - rr - 2.0) as i32..=(rx + rr + 2.0) as i32 {
            let (dx, dy) = (pxx as f32 + 0.5 - rx, py as f32 + 0.5 - ry);
            let d = (dx * dx + dy * dy).sqrt();
            if d > rr + 1.0 { continue; }
            let ring = |r: f32| (1.0 - (d - r).abs()).max(0.0);
            let mut k = ring(rr) * 0.8 + ring(rr * 0.66) * 0.3 + ring(rr * 0.33) * 0.3;
            if dx.abs() < 0.5 || dy.abs() < 0.5 { k += 0.2; }
            let a = dy.atan2(dx);
            let behind = (sweep - a).rem_euclid(TAU);
            if d < rr { k += (1.0 - behind / 1.4).max(0.0).powi(2) * 0.45; }
            b.add(pxx, py, CYAN, k);
        }
    }
    b.line((rx, ry), (rx + sweep.cos() * rr, ry + sweep.sin() * rr), CYAN, 0.9);
    for i in 0..4 {
        let (a, d) = (hash(i, 90) * TAU, (0.3 + 0.6 * hash(i, 91)) * rr);
        let lit = (1.0 - ((sweep - a).rem_euclid(TAU)) / 2.5).max(0.0);
        let col = if i == 2 { ROSE } else { AMBER };
        b.dot(rx + a.cos() * d, ry + a.sin() * d, 1.8, col, 0.25 + 1.2 * lit);
    }

    // ── Bloom, scanlines, flicker, the glass ──
    let mut glow = b.px.clone();
    for _ in 0..2 { box_blur(&mut glow, w, h, 3); }
    let flicker = 0.96 + 0.04 * (ph * 5.0).sin();
    let mut out = image::RgbaImage::new(FW, FH);
    let corner = 11.0f32;
    for y in 0..h {
        for x in 0..w {
            let e = b.px[y * w + x];
            let g = glow[y * w + x];
            let scan = if y % 2 == 0 { 1.0 } else { 0.84 };
            let (u, v) = (x as f32 / w as f32 - 0.5, y as f32 / h as f32 - 0.5);
            let vig = 1.0 - (u * u + v * v) * 0.7;
            let mut c = [0.0f32; 4];
            for i in 0..3 { c[i] = (GLASS[i] + (e[i] + g[i] * 0.9) * scan * flicker) * vig; }
            // Rounded corners, to sit inside the bezel.
            let (qx, qy) = ((x as f32 + 0.5).min(w as f32 - x as f32 - 0.5), (y as f32 + 0.5).min(h as f32 - y as f32 - 0.5));
            let a = if qx < corner && qy < corner {
                (corner - ((corner - qx).powi(2) + (corner - qy).powi(2)).sqrt() + 0.5).clamp(0.0, 1.0)
            } else { 1.0 };
            c[3] = a * 255.0;
            out.put_pixel(x as u32, y as u32, image::Rgba([c[0].min(255.0) as u8, c[1].min(255.0) as u8, c[2].min(255.0) as u8, c[3] as u8]));
        }
    }
    out
}

fn box_blur(buf: &mut [[f32; 3]], w: usize, h: usize, r: usize) {
    let mut tmp = buf.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (x.saturating_sub(r), (x + r).min(w - 1));
            let mut s = [0.0; 3];
            for xx in a..=b { for i in 0..3 { s[i] += buf[y * w + xx][i]; } }
            let n = (b - a + 1) as f32;
            tmp[y * w + x] = [s[0] / n, s[1] / n, s[2] / n];
        }
    }
    for y in 0..h {
        for x in 0..w {
            let (a, b) = (y.saturating_sub(r), (y + r).min(h - 1));
            let mut s = [0.0; 3];
            for yy in a..=b { for i in 0..3 { s[i] += tmp[yy * w + x][i]; } }
            let n = (b - a + 1) as f32;
            buf[y * w + x] = [s[0] / n, s[1] / n, s[2] / n];
        }
    }
}

/// The loop's frames, drawn once (on the hangar's warm-up thread).
pub fn frames() -> &'static Vec<Arc<image::RgbaImage>> {
    static F: OnceLock<Vec<Arc<image::RgbaImage>>> = OnceLock::new();
    F.get_or_init(|| (0..FRAMES).map(ScreenLoop::frame).collect())
}

/// The screen loop frame by frame, so the web's warm-up can draw one frame
/// per background job instead of all of them in one.
pub struct ScreenLoop;

impl ScreenLoop {
    /// Frame `index` of the loop, drawn once by whichever caller asks first.
    pub fn frame(index: usize) -> Arc<image::RgbaImage> {
        static DRAWN: OnceLock<Vec<OnceLock<Arc<image::RgbaImage>>>> = OnceLock::new();
        let drawn = DRAWN.get_or_init(|| (0..FRAMES).map(|_| OnceLock::new()).collect());
        let paint = || Arc::new(draw(index as f32 / FRAMES as f32));
        drawn.get(index).map_or_else(paint, |cell| cell.get_or_init(paint).clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `HANGAR_SCREEN=<dir>`: write the frames out to look at.
    #[test]
    fn the_screen_loop_draws() {
        let f = frames();
        assert_eq!(f.len(), FRAMES);
        assert_eq!(f[0].dimensions(), (FW, FH));
        if let Ok(dir) = std::env::var("HANGAR_SCREEN") {
            for (i, img) in f.iter().enumerate() { img.save(format!("{dir}/screen_{i:02}.png")).unwrap(); }
        }
    }
}
