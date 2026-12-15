//! Text in the logo's style (white-to-`foot` fill, a dark outline, a wide glow), built a row at
//! a time so a warm-up on the web can stop between rows. Every row is computed exactly as the
//! whole-picture build computed it, so a picture built in steps is the same picture.

use std::sync::Arc;

use crate::web_steps::StepDeadline;

/// What the build is working on; each stage passes over every row once.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Grow,
    Across(u8),
    Down(u8),
    Compose,
    Done,
}

/// Rounds of the across-then-down box blur that softens the glow.
const BLUR_ROUNDS: u8 = 3;

/// A picture of glowing text part way through its build.
pub struct GlowTextBuild {
    width: i32,
    height: i32,
    /// Where the letters' fill runs from white to the foot colour: (top, height).
    fill_span: (f32, f32),
    colours: ([u8; 3], [u8; 3]),
    alpha: Vec<f32>,
    outline: Vec<f32>,
    glow: Vec<f32>,
    across: Vec<f32>,
    radii: (i32, i32),
    stage: Stage,
    row: i32,
    picture: image::RgbaImage,
}

impl GlowTextBuild {
    /// Lays out and rasterises the glyphs; the rest is left to [`Self::step`]. `None` if the
    /// font cannot be read.
    pub fn new(text: &str, px: f32, glow_rgb: [u8; 3], foot: [u8; 3]) -> Option<Self> {
        let font = fontdue::Font::from_bytes(&include_bytes!("../assets/font.ttf")[..], fontdue::FontSettings::default()).ok()?;
        // Everything below was tuned at the logo's 260 px; it scales with size.
        let k = px / 260.0;
        let spacing = 22.0f32 * k;
        let metrics = font.horizontal_line_metrics(px)?;
        let pad = (70.0 * k).round().max(8.0) as i32;
        let glyphs: Vec<(fontdue::Metrics, Vec<u8>)> = text.chars().map(|c| font.rasterize(c, px)).collect();
        let text_width: f32 = glyphs.iter().map(|(m, _)| m.advance_width + spacing).sum::<f32>() - spacing;
        let line_height = metrics.ascent - metrics.descent;
        let (w, h) = (text_width.ceil() as i32 + pad * 2, line_height.ceil() as i32 + pad * 2);
        let mut alpha = vec![0f32; (w * h) as usize];
        let mut pen = pad as f32;
        for (m, bmp) in &glyphs {
            let gx = (pen + m.xmin as f32).round() as i32;
            let gy = (pad as f32 + metrics.ascent - (m.height as f32 + m.ymin as f32)).round() as i32;
            Self::stamp_glyph(&mut alpha, (w, h), (gx, gy), (m, bmp));
            pen += m.advance_width + spacing;
        }
        let len = alpha.len();
        Some(Self {
            width: w,
            height: h,
            fill_span: (pad as f32, line_height),
            colours: (glow_rgb, foot),
            alpha,
            outline: vec![0f32; len],
            glow: Vec::new(),
            across: vec![0f32; len],
            radii: ((7.0 * k).round().max(2.0) as i32, (26.0 * k).round().max(4.0) as i32),
            stage: Stage::Grow,
            row: 0,
            picture: image::RgbaImage::new(w.max(0) as u32, h.max(0) as u32),
        })
    }

    /// The whole picture, built now.
    pub fn build_now(text: &str, px: f32, glow_rgb: [u8; 3], foot: [u8; 3]) -> Option<Arc<image::RgbaImage>> {
        let mut build = Self::new(text, px, glow_rgb, foot)?;
        while !build.advance_row() {}
        Some(build.finish())
    }

    /// Builds rows until the picture is done (true) or the step's time is up (false).
    pub fn step(&mut self, deadline: &StepDeadline) -> bool {
        loop {
            if self.advance_row() {
                return true;
            }
            if deadline.is_past() {
                return false;
            }
        }
    }

    /// The finished picture.
    pub fn finish(self) -> Arc<image::RgbaImage> {
        Arc::new(self.picture)
    }

    fn stamp_glyph(alpha: &mut [f32], (w, height): (i32, i32), (gx, gy): (i32, i32), (metrics, bmp): (&fontdue::Metrics, &Vec<u8>)) {
        let glyph_w = metrics.width as i32;
        for yy in 0..metrics.height as i32 {
            for xx in 0..glyph_w {
                let (x, y) = (gx + xx, gy + yy);
                if x >= 0 && y >= 0 && x < w && y < height {
                    let coverage = bmp[(yy * glyph_w + xx) as usize] as f32 / 255.0;
                    let i = (y * w + x) as usize;
                    alpha[i] = alpha[i].max(coverage);
                }
            }
        }
    }

    /// Does one row of the current stage; true once every stage is done.
    fn advance_row(&mut self) -> bool {
        let y = self.row;
        match self.stage {
            Stage::Grow => self.grow_row(y),
            Stage::Across(_) => self.blur_across_row(y),
            Stage::Down(_) => self.blur_down_row(y),
            Stage::Compose => self.compose_row(y),
            Stage::Done => return true,
        }
        self.row += 1;
        if self.row >= self.height {
            self.row = 0;
            self.stage = match self.stage {
                Stage::Grow => {
                    // Glow: the outline, blurred wide.
                    self.glow = self.outline.clone();
                    Stage::Across(0)
                }
                Stage::Across(round) => Stage::Down(round),
                Stage::Down(round) if round + 1 < BLUR_ROUNDS => Stage::Across(round + 1),
                Stage::Down(_) => Stage::Compose,
                Stage::Compose | Stage::Done => Stage::Done,
            };
        }
        self.stage == Stage::Done
    }

    /// Outline: the glyphs grown by a few px.
    fn grow_row(&mut self, y: i32) {
        for x in 0..self.width {
            self.outline[(y * self.width + x) as usize] = self.disc_max(x, y);
        }
    }

    fn disc_max(&self, x: i32, y: i32) -> f32 {
        let (w, height, r) = (self.width, self.height, self.radii.0);
        let mut grown = 0f32;
        for dy in -r..=r {
            for dx in -r..=r {
                let (xx, yy) = (x + dx, y + dy);
                if dx * dx + dy * dy <= r * r && xx >= 0 && yy >= 0 && xx < w && yy < height {
                    grown = grown.max(self.alpha[(yy * w + xx) as usize]);
                }
            }
        }
        grown
    }

    fn blur_across_row(&mut self, y: i32) {
        let (w, r) = (self.width, self.radii.1);
        for x in 0..w {
            let (lo, hi) = ((x - r).max(0), (x + r).min(w - 1));
            self.across[(y * w + x) as usize] = (lo..=hi).map(|xx| self.glow[(y * w + xx) as usize]).sum::<f32>() / (hi - lo + 1) as f32;
        }
    }

    fn blur_down_row(&mut self, y: i32) {
        let (w, height, r) = (self.width, self.height, self.radii.1);
        for x in 0..w {
            let (lo, hi) = ((y - r).max(0), (y + r).min(height - 1));
            self.glow[(y * w + x) as usize] = (lo..=hi).map(|yy| self.across[(yy * w + x) as usize]).sum::<f32>() / (hi - lo + 1) as f32;
        }
    }

    fn compose_row(&mut self, y: i32) {
        let (glow_rgb, foot) = self.colours;
        let t = ((y as f32 - self.fill_span.0) / self.fill_span.1).clamp(0.0, 1.0);
        // Fill: white at the top to `foot` at the foot of the letters.
        let fill = [0, 1, 2].map(|k| 255.0 + (foot[k] as f32 - 255.0) * t);
        let edge = [22.0, 14.0, 52.0];
        let gl = glow_rgb.map(|v| v as f32);
        for x in 0..self.width {
            let i = (y * self.width + x) as usize;
            let (fa, oa, ga) = (self.alpha[i], self.outline[i], (self.glow[i] * 1.6).min(1.0) * 0.75);
            // Glow under the outline under the fill, composited straight.
            let mut colour = [0f32; 3];
            let mut cover = 0f32;
            for (col, al) in [(gl, ga), (edge, oa), (fill, fa)] {
                for k in 0..3 { colour[k] = col[k] * al + colour[k] * (1.0 - al); }
                cover = al + cover * (1.0 - al);
            }
            let pixel = if cover < 0.004 {
                image::Rgba([0, 0, 0, 0])
            } else {
                let n = |k: usize| (colour[k] / cover.max(1e-3)).clamp(0.0, 255.0) as u8;
                image::Rgba([n(0), n(1), n(2), (cover * 255.0) as u8])
            };
            self.picture.put_pixel(x as u32, y as u32, pixel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::GlowTextBuild;

    /// Built a row per step, the picture is the one built in one go.
    #[test]
    fn stepped_build_is_the_whole_build() {
        let whole = GlowTextBuild::build_now("SUN DEVOURER", 170.0, [255, 80, 60], [255, 167, 157]).expect("font reads");
        let mut stepped = GlowTextBuild::new("SUN DEVOURER", 170.0, [255, 80, 60], [255, 167, 157]).expect("font reads");
        let mut steps = 0;
        while !stepped.step(&crate::web_steps::StepDeadline::past()) { steps += 1; }
        assert!(steps > 100, "one row per step when every step is out of time ({steps})");
        assert!(*stepped.finish() == *whole);
        assert!(whole.pixels().any(|p| p[3] > 200), "the text is drawn");
    }
}
