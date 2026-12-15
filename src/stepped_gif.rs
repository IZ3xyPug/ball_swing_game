//! A GIF decoded a frame per step, each frame fitted to its sprite exactly as
//! `AnimatedSprite::new` fits it, so web warm-ups can spread a decode over many frames.

use image::AnimationDecoder;
use quartz::AnimatedSprite;

/// A GIF part way through its decode.
pub struct SteppedGif {
    frames: image::Frames<'static>,
    size: (f32, f32),
    fitted: Vec<image::RgbaImage>,
}

impl SteppedGif {
    /// Starts decoding `gif` for a sprite of `size`; `None` if it is not a GIF.
    pub fn new(gif: &'static [u8], size: (f32, f32)) -> Option<Self> {
        let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(gif)).ok()?;
        Some(Self { frames: decoder.into_frames(), size, fitted: Vec::new() })
    }

    /// Decodes the next frame, shows it whole to `seen`, and keeps it fitted. `Ok(true)` once
    /// every frame is in; `Err` if a frame is broken.
    pub fn step(&mut self, seen: impl FnOnce(&image::RgbaImage)) -> Result<bool, String> {
        let Some(frame) = self.frames.next() else { return Ok(true) };
        let frame = frame.map_err(|error| format!("Failed to decode frame: {error}"))?.into_buffer();
        seen(&frame);
        self.fitted.push(Self::fit(frame, self.size));
        Ok(false)
    }

    /// The animation at `fps`, once every frame is in; `None` for a GIF with no frames.
    pub fn finish(self, fps: f32) -> Option<AnimatedSprite> {
        (!self.fitted.is_empty()).then(|| AnimatedSprite::from_frames(self.fitted, self.size, fps))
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
    use super::SteppedGif;

    /// Decoded in steps, a shop demo clip is the engine's own decode, frame for frame.
    #[test]
    fn stepped_decode_matches_the_engine_decode() {
        let gif: &'static [u8] = include_bytes!("../assets/upgrade_demos/heart.gif");
        let size = crate::shop_demos::DEMO_SIZE;
        let mut decode = SteppedGif::new(gif, size).expect("a GIF");
        while !decode.step(|_| {}).expect("frames decode") {}
        let stepped = decode.finish(15.0).expect("frames");
        let engine = quartz::AnimatedSprite::new(gif, size, 15.0).expect("engine decodes the clip");
        assert_eq!(stepped.frame_count(), engine.frame_count());
        for (ours, theirs) in stepped.frame_images().iter().zip(engine.frame_images()) {
            assert!(**ours == **theirs, "frames differ");
        }
    }
}
