//! A screen wider than 16:9 (a 20:9 phone) shows the canvas centred with the world carrying on
//! past both sides, so every backdrop has to reach past the canvas's 0..VW. Fixed backdrops are
//! authored `SIDE_BLEED` wider on each side, their art widened to match so a 16:9 screen sees
//! exactly what it did; layers sized from the window ask `ScreenReach`.

use std::sync::Arc;

use quartz::Canvas;

use crate::constants::VW;

/// How far fixed backdrops reach past each side of the canvas: enough for a 24:9 screen.
pub const SIDE_BLEED: f32 = VW * 0.25;

/// The window as the canvas's unzoomed units see it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenReach {
    /// The window's width in virtual units, never under the canvas's own.
    pub view_w: f32,
}

impl ScreenReach {
    /// The window this frame was laid out for (the canvas itself before the first layout).
    pub fn of(canvas: &Canvas) -> Self {
        let width = canvas.actual_size().0 / canvas.base_scale().max(1e-4);
        Self { view_w: width.max(VW) }
    }

    /// Virtual units the window shows past each side of the canvas.
    pub fn side(self) -> f32 {
        (self.view_w - VW) * 0.5
    }
}

/// Art widened for a backdrop that reaches `SIDE_BLEED` past both sides: the picture keeps its
/// middle, and the renderer's cover-fit crops a box widened by the same share exactly as before.
pub struct WideArt;

impl WideArt {
    /// The share a backdrop `VW` wide grows by.
    pub const GROWTH: f32 = (VW + SIDE_BLEED * 2.0) / VW;

    /// `image` widened by `growth`, the new sides continuing it as a repeat (star fields).
    pub fn wrapped(image: &image::RgbaImage, growth: f32) -> Arc<image::RgbaImage> {
        Self::widened(image, growth, |x, width| x.rem_euclid(width))
    }

    /// `image` widened by `growth`, the new sides mirroring its edges (photographs, gradients).
    pub fn mirrored(image: &image::RgbaImage, growth: f32) -> Arc<image::RgbaImage> {
        Self::widened(image, growth, |x, width| {
            let folded = x.rem_euclid(width * 2);
            if folded < width { folded } else { width * 2 - 1 - folded }
        })
    }

    fn widened(image: &image::RgbaImage, growth: f32, column: impl Fn(i64, i64) -> i64) -> Arc<image::RgbaImage> {
        let (width, height) = image.dimensions();
        let wide = ((width as f32 * growth).round() as u32).max(width);
        let pad = i64::from((wide - width) / 2);
        Arc::new(image::RgbaImage::from_fn(wide, height, |x, y| {
            let source = column(i64::from(x) - pad, i64::from(width));
            *image.get_pixel(u32::try_from(source).unwrap_or(0), y)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widened_art_keeps_its_middle_and_its_crop() {
        let img = image::RgbaImage::from_fn(16, 4, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        for wide in [WideArt::wrapped(&img, WideArt::GROWTH), WideArt::mirrored(&img, WideArt::GROWTH)] {
            assert_eq!(wide.dimensions(), (24, 4));
            // The middle is the original, column for column.
            for x in 0..16 {
                assert_eq!(wide.get_pixel(x + 4, 1), img.get_pixel(x, 1));
            }
            // Same aspect growth as the box, so a cover-fit crops the same rows.
            let box_growth = (VW + SIDE_BLEED * 2.0) / VW;
            assert!((wide.width() as f32 / img.width() as f32 - box_growth).abs() < 1e-3);
        }
        let mirrored = WideArt::mirrored(&img, WideArt::GROWTH);
        assert_eq!(mirrored.get_pixel(3, 0)[0], 0, "mirrors at the left edge");
        assert_eq!(mirrored.get_pixel(20, 0)[0], 15, "mirrors at the right edge");
        let wrapped = WideArt::wrapped(&img, WideArt::GROWTH);
        assert_eq!(wrapped.get_pixel(3, 0)[0], 15, "repeats at the left edge");
    }
}
