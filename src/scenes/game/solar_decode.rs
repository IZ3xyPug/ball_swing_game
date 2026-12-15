//! The space sun's corona animation, decoded a frame per step: whole, its decode held a web frame
//! for 159 ms. The frames are fitted to the sprite exactly as `AnimatedSprite::new` fits them,
//! and the surface line is measured on the same pass over the full-size frames.

use image::AnimationDecoder;
use quartz::AnimatedSprite;

/// The corona part way through its decode.
pub struct SolarDecode {
    frames: image::Frames<'static>,
    size: (f32, f32),
    fitted: Vec<image::RgbaImage>,
    /// Each row's share of bright pixels, summed over the frames so far.
    row_coverage: Vec<f32>,
    frame_size: (usize, usize),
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
        let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(gif)).ok()?;
        Some(Self { frames: decoder.into_frames(), size, fitted: Vec::new(), row_coverage: Vec::new(), frame_size: (0, 0) })
    }

    /// Decodes the next frame. `Ok(true)` once every frame is in; `Err` if a frame is broken.
    pub fn step(&mut self) -> Result<bool, String> {
        let Some(frame) = self.frames.next() else { return Ok(true) };
        let frame = frame.map_err(|error| format!("Failed to decode frame: {error}"))?.into_buffer();
        self.measure(&frame);
        self.fitted.push(Self::fit(frame, self.size));
        Ok(false)
    }

    /// The animation at `fps`, once every frame is in.
    pub fn finish(self, fps: f32, default_ratio: f32) -> Result<SolarAnimation, String> {
        if self.fitted.is_empty() {
            return Err("GIF has no frames".to_string());
        }
        let surface_ratio = self.surface_ratio(default_ratio);
        Ok(SolarAnimation { sprite: AnimatedSprite::from_frames(self.fitted, self.size, fps), surface_ratio })
    }

    fn measure(&mut self, frame: &image::RgbaImage) {
        if self.row_coverage.is_empty() {
            self.frame_size = (frame.width() as usize, frame.height() as usize);
            self.row_coverage = vec![0.0; self.frame_size.1];
        }
        let (w, height) = self.frame_size;
        for y in 0..height {
            let covered = (0..w).filter(|&x| {
                let p = frame.get_pixel(x as u32, y as u32);
                0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32 >= Self::LUMA_MIN
            }).count();
            self.row_coverage[y] += covered as f32 / w as f32;
        }
    }

    /// The lowest row that is bright across enough of the picture, on average over the frames.
    fn surface_ratio(&self, default_ratio: f32) -> f32 {
        let (w, height) = self.frame_size;
        if height < 2 || w == 0 {
            return default_ratio;
        }
        let inv_n = 1.0 / self.fitted.len() as f32;
        (0..height).rev()
            .find(|&y| self.row_coverage[y] * inv_n >= Self::COVERAGE_THRESHOLD)
            .map_or(default_ratio, |y| (y as f32 / (height - 1) as f32).clamp(0.0, 1.0))
    }

    /// Fits a frame inside the sprite, keeping its aspect, centred on a transparent canvas.
    fn fit(frame: image::RgbaImage, size: (f32, f32)) -> image::RgbaImage {
        let tw = size.0.round().max(1.0) as u32;
        let th = size.1.round().max(1.0) as u32;
        let (fw, fh) = (frame.width(), frame.height());
        if fw == tw && fh == th {
            return frame;
        }
        let scale = (tw as f32 / fw as f32).min(th as f32 / fh as f32);
        let rw = (fw as f32 * scale).round().max(1.0) as u32;
        let rh = (fh as f32 * scale).round().max(1.0) as u32;
        let resized = image::imageops::resize(&frame, rw, rh, image::imageops::FilterType::Nearest);
        let mut canvas = image::RgbaImage::from_pixel(tw, th, image::Rgba([0, 0, 0, 0]));
        image::imageops::overlay(&mut canvas, &resized, i64::from(tw.saturating_sub(rw) / 2), i64::from(th.saturating_sub(rh) / 2));
        canvas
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
