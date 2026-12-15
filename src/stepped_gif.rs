//! A GIF decoded a frame per step, each frame fitted to its sprite exactly as
//! `AnimatedSprite::new` fits it, so web warm-ups can spread a decode over many frames.

use image::AnimationDecoder;
use quartz::AnimatedSprite;

/// A GIF part way through its decode.
pub struct SteppedGif {
    frames: image::Frames<'static>,
    size: (f32, f32),
    fitted: Vec<image::RgbaImage>,
    /// Frames kept at the GIF's own scale and drawn with hard pixels (`pixel_art`).
    own_scale: bool,
}

impl SteppedGif {
    /// Starts decoding `gif` for a sprite of `size`; `None` if it is not a GIF.
    pub fn new(gif: &'static [u8], size: (f32, f32)) -> Option<Self> {
        let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(gif)).ok()?;
        Some(Self { frames: decoder.into_frames(), size, fitted: Vec::new(), own_scale: false })
    }

    /// Starts decoding pixel art `gif` for a sprite of `size`: each frame kept at its own scale,
    /// padded to the sprite's shape, and drawn with hard pixels. The GPU enlarges it as the
    /// nearest resize here did, which held each comet frame at 2.8 MB instead of 0.26 MB.
    pub fn pixel_art(gif: &'static [u8], size: (f32, f32)) -> Option<Self> {
        Self::new(gif, size).map(|decode| Self { own_scale: true, ..decode })
    }

    /// Decodes the next frame, shows it whole to `seen`, and keeps it fitted. `Ok(true)` once
    /// every frame is in; `Err` if a frame is broken.
    pub fn step(&mut self, seen: impl FnOnce(&image::RgbaImage)) -> Result<bool, String> {
        let Some(frame) = self.frames.next() else { return Ok(true) };
        let frame = frame.map_err(|error| format!("Failed to decode frame: {error}"))?.into_buffer();
        seen(&frame);
        self.fitted.push(if self.own_scale { Self::pad(frame, self.size) } else { Self::fit(frame, self.size) });
        Ok(false)
    }

    /// The animation at `fps`, once every frame is in; `None` for a GIF with no frames.
    pub fn finish(self, fps: f32) -> Option<AnimatedSprite> {
        let own_scale = self.own_scale;
        (!self.fitted.is_empty()).then(|| {
            let sprite = AnimatedSprite::from_frames(self.fitted, self.size, fps);
            sprite.mark_frames(own_scale);
            sprite
        })
    }

    /// Centres a frame, at its own scale, on a transparent canvas of the sprite's shape.
    fn pad(frame: image::RgbaImage, size: (f32, f32)) -> image::RgbaImage {
        let aspect = size.0 / size.1.max(1.0);
        let (fw, fh) = frame.dimensions();
        let (tw, th) = if fw as f32 >= fh as f32 * aspect {
            (fw, (fw as f32 / aspect).round().max(1.0) as u32)
        } else {
            ((fh as f32 * aspect).round().max(1.0) as u32, fh)
        };
        if (tw, th) == (fw, fh) {
            return frame;
        }
        let mut canvas = image::RgbaImage::from_pixel(tw, th, image::Rgba([0, 0, 0, 0]));
        image::imageops::overlay(&mut canvas, &frame, i64::from((tw - fw) / 2), i64::from((th - fh) / 2));
        canvas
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

    /// Pixel art keeps its frames at their own size, padded to the sprite's shape and marked to
    /// draw sharp: enlarged nearest, as the GPU draws them, they are the engine's fitted frames.
    #[test]
    fn pixel_art_frames_keep_their_own_size() {
        let gif: &'static [u8] = include_bytes!("../assets/comet.gif");
        let size = (840.0, 840.0);
        let mut decode = SteppedGif::pixel_art(gif, size).expect("a GIF");
        while !decode.step(|_| {}).expect("frames decode") {}
        let sprite = decode.finish(16.0).expect("frames");
        let engine = quartz::AnimatedSprite::new(gif, size, 16.0).expect("engine decodes the comet");
        assert_eq!(sprite.frame_count(), engine.frame_count());
        for (ours, theirs) in sprite.frame_images().iter().zip(engine.frame_images()) {
            assert_eq!(ours.dimensions(), (256, 256));
            assert!(quartz::is_pixel_art(ours), "a frame is not marked as pixel art");
            let enlarged = image::imageops::resize(&**ours, 840, 840, image::imageops::FilterType::Nearest);
            let differing = enlarged.pixels().zip(theirs.pixels()).filter(|(a, b)| a != b).count();
            assert!(differing * 200 < 840 * 840, "{differing} pixels differ from the engine's frame");
        }
    }
}
