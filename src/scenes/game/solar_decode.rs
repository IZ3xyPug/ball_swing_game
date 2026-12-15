//! The space sun's corona animation, decoded a frame per step: whole, its decode held a web frame
//! for 159 ms. The frames are fitted to the sprite exactly as `AnimatedSprite::new` fits them,
//! and the surface line is measured on the same pass over the full-size frames.

use quartz::AnimatedSprite;

use crate::stepped_gif::SteppedGif;

/// The corona part way through its decode.
pub struct SolarDecode {
    gif: SteppedGif,
    /// Each row's share of bright pixels, summed over the frames so far.
    row_coverage: Vec<f32>,
    frame_size: (usize, usize),
    frames_seen: usize,
}

/// What the decode yields: the animation and where its surface line sits (0 top, 1 bottom).
pub struct SolarAnimation {
    pub sprite: AnimatedSprite,
    pub surface_ratio: f32,
}

impl SolarDecode {
    const LUMA_MIN: f32 = 120.0;
    const COVERAGE_THRESHOLD: f32 = 0.35;

    /// Starts decoding `gif` for a sprite of `size`; `None` if it is not a GIF.
    pub fn new(gif: &'static [u8], size: (f32, f32)) -> Option<Self> {
        Some(Self { gif: SteppedGif::new(gif, size)?, row_coverage: Vec::new(), frame_size: (0, 0), frames_seen: 0 })
    }

    /// Decodes the next frame. `Ok(true)` once every frame is in; `Err` if a frame is broken.
    pub fn step(&mut self) -> Result<bool, String> {
        let Self { gif, row_coverage, frame_size, frames_seen } = self;
        gif.step(|frame| {
            Self::measure(row_coverage, frame_size, frame);
            *frames_seen += 1;
        })
    }

    /// The animation at `fps`, once every frame is in.
    pub fn finish(self, fps: f32, default_ratio: f32) -> Result<SolarAnimation, String> {
        let surface_ratio = self.surface_ratio(default_ratio);
        let sprite = self.gif.finish(fps).ok_or_else(|| "GIF has no frames".to_string())?;
        Ok(SolarAnimation { sprite, surface_ratio })
    }

    fn measure(row_coverage: &mut Vec<f32>, frame_size: &mut (usize, usize), frame: &image::RgbaImage) {
        if row_coverage.is_empty() {
            *frame_size = (frame.width() as usize, frame.height() as usize);
            *row_coverage = vec![0.0; frame_size.1];
        }
        let (w, height) = *frame_size;
        for y in 0..height {
            let covered = (0..w).filter(|&x| {
                let p = frame.get_pixel(x as u32, y as u32);
                0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32 >= Self::LUMA_MIN
            }).count();
            row_coverage[y] += covered as f32 / w as f32;
        }
    }

    /// The lowest row that is bright across enough of the picture, on average over the frames.
    fn surface_ratio(&self, default_ratio: f32) -> f32 {
        let (w, height) = self.frame_size;
        if height < 2 || w == 0 || self.frames_seen == 0 {
            return default_ratio;
        }
        let inv_n = 1.0 / self.frames_seen as f32;
        (0..height).rev()
            .find(|&y| self.row_coverage[y] * inv_n >= Self::COVERAGE_THRESHOLD)
            .map_or(default_ratio, |y| (y as f32 / (height - 1) as f32).clamp(0.0, 1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::SolarDecode;

    /// Decoded in steps, the corona is the engine's own decode, frame for frame.
    #[test]
    fn stepped_decode_matches_the_engine_decode() {
        let gif: &'static [u8] = include_bytes!("../../../assets/corona_v5.gif");
        let size = (240.0, 135.0);
        let mut decode = SolarDecode::new(gif, size).expect("corona is a GIF");
        while !decode.step().expect("frames decode") {}
        let stepped = decode.finish(12.0, 0.5).expect("corona has frames");
        let engine = quartz::AnimatedSprite::new(gif, size, 12.0).expect("engine decodes the corona");
        assert_eq!(stepped.sprite.frame_count(), engine.frame_count());
        for (ours, theirs) in stepped.sprite.frame_images().iter().zip(engine.frame_images()) {
            assert!(**ours == **theirs, "frames differ");
        }
        assert!((0.0..=1.0).contains(&stepped.surface_ratio));
    }
}
