//! HUD pictures painted once and shared, and readouts built from them.
//!
//! The renderer keys a texture on its `Arc`, so a HUD that repaints a value
//! into a new picture uploads a new texture each time the value moves: the
//! x/y meters did that about once a frame and the hearts row every tick
//! (`target/RENDER_AUDIT.md`, G1/G2). Here every picture is painted once per
//! content and handed back as the same `Arc`; a number is a row of glyph
//! cells over a fixed frame, so a moving value only swaps which shared cell
//! each slot shows.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use image::RgbaImage;
use quartz::Context;
use quartz::{Canvas, Color, GameObject, Image, ShapeType};

use crate::constants::{C_OXY_FULL, C_OXY_LOW, C_OXY_MID, OXYGEN_BAR_H, OXYGEN_BAR_W};
use crate::images::{draw_block_char, draw_digit_7seg, draw_rect, hearts_img};

/// One character cell of a seven-segment readout, painted with the same
/// strokes the one-picture counters used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphCell {
    pub ch: u8,
    pub scale: u32,
    pub size: (u32, u32),
    /// Row of the digit's top edge inside the cell.
    pub top: u32,
    pub colour: [u8; 4],
}

impl GlyphCell {
    fn paint(self) -> RgbaImage {
        let mut img = RgbaImage::new(self.size.0.max(1), self.size.1.max(1));
        match self.ch {
            b'0'..=b'9' => draw_digit_7seg(&mut img, 0, self.top, self.scale, self.ch - b'0', self.colour),
            b'-' => draw_rect(&mut img, 10, self.top + 25, 24, 5, self.colour),
            b'+' => {
                draw_rect(&mut img, 10, self.top + 25, 24, 5, self.colour);
                draw_rect(&mut img, 20, self.top + 13, 5, 28, self.colour);
            }
            _ => {}
        }
        img
    }
}

/// What a cached HUD picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PictureKey {
    Hearts { full: u32, max: u32 },
    Glyph(GlyphCell),
    Solid([u8; 4]),
    Frame(FrameKind),
}

/// The fixed part of a readout: everything but its characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FrameKind {
    XMeter,
    YMeter,
    Score,
    /// The META counter's gem, without digits.
    MetaGem,
    /// The oxygen bar's panel without its fill or label.
    Oxygen { width: u32, height: u32 },
    /// The oxygen bar's "O2" label alone, drawn over the fill.
    OxygenLabel { width: u32, height: u32 },
}

impl FrameKind {
    fn paint(self) -> RgbaImage {
        match self {
            Self::XMeter => {
                let mut img = Self::panel(420, 86, [170, 170, 190, 255]);
                let mark = [255, 180, 100, 255];
                for (x, y) in [(18, 16), (46, 16), (32, 30), (18, 44), (46, 44)] {
                    draw_rect(&mut img, x, y, 14, 14, mark);
                }
                img
            }
            Self::YMeter => {
                let mut img = Self::panel(420, 86, [170, 170, 190, 255]);
                let mark = [120, 220, 255, 255];
                draw_rect(&mut img, 18, 16, 14, 34, mark);
                for (x, y) in [(32, 16), (32, 33), (46, 33), (46, 50)] {
                    draw_rect(&mut img, x, y, 14, 17, mark);
                }
                img
            }
            Self::Score => Self::panel(420, 98, [255, 205, 120, 255]),
            Self::MetaGem => crate::hud::meta_counter_img(0, false),
            Self::Oxygen { width, height } => Self::panel(width, height, [180, 180, 200, 255]),
            Self::OxygenLabel { width, height } => {
                let mut img = RgbaImage::new(width, height);
                let scale = (height / 6).max(2);
                draw_block_char(&mut img, 8, height / 2 - scale * 2, scale, b'O', [220, 220, 240, 220]);
                img
            }
        }
    }

    /// A dark glass panel with a two-pixel border.
    fn panel(width: u32, height: u32, border: [u8; 4]) -> RgbaImage {
        let mut img = RgbaImage::new(width, height);
        draw_rect(&mut img, 0, 0, width, height, [15, 18, 28, 210]);
        draw_rect(&mut img, 0, 0, width, 2, border);
        draw_rect(&mut img, 0, height - 2, width, 2, border);
        draw_rect(&mut img, 0, 0, 2, height, border);
        draw_rect(&mut img, width - 2, 0, 2, height, border);
        img
    }
}

/// The shared HUD pictures, one `Arc` per content for the life of the process.
pub struct HudPictures;

impl HudPictures {
    /// The hearts row with `full` of `max` hearts filled.
    pub fn hearts(full: u32, max: u32) -> Arc<RgbaImage> {
        Self::shared(PictureKey::Hearts { full, max }, || hearts_img(full, max))
    }

    pub fn glyph(cell: GlyphCell) -> Arc<RgbaImage> {
        Self::shared(PictureKey::Glyph(cell), || cell.paint())
    }

    /// A 1x1 picture of one colour, for washes that fade by their tint's
    /// alpha (exact: alpha is linear on every path, colour tints are not).
    pub fn solid(rgba: [u8; 4]) -> Arc<RgbaImage> {
        Self::shared(PictureKey::Solid(rgba), || RgbaImage::from_pixel(1, 1, image::Rgba(rgba)))
    }

    pub fn meta_gem() -> Arc<RgbaImage> {
        Self::frame(FrameKind::MetaGem)
    }

    pub fn frame(kind: FrameKind) -> Arc<RgbaImage> {
        Self::shared(PictureKey::Frame(kind), || kind.paint())
    }

    /// A rectangle `Image` of `size` showing `picture` untinted.
    pub fn rect(picture: Arc<RgbaImage>, size: (f32, f32)) -> Image {
        Image { recolor: None, shape: ShapeType::Rectangle(0.0, size, 0.0), image: picture, color: None }
    }

    fn shared(key: PictureKey, paint: impl FnOnce() -> RgbaImage) -> Arc<RgbaImage> {
        static CACHE: OnceLock<Mutex<HashMap<PictureKey, Arc<RgbaImage>>>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let mut pictures = cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        pictures.entry(key).or_insert_with(|| Arc::new(paint())).clone()
    }
}

/// A number shown as a row of glyph objects over a frame object.
#[derive(Clone, Copy, Debug)]
pub struct Readout {
    /// The frame object's name; slot `i` is `{name}_glyph{i}`.
    pub name: &'static str,
    pub slots: usize,
    /// Left edge of the first cell and the step between cells, from the frame's left edge.
    pub first_x: f32,
    pub step: f32,
    /// The cell every slot paints, with `ch` left unset.
    pub cell: GlyphCell,
}

impl Readout {
    /// The x meter: a sign and up to seven digits, as `x_counter_img` laid them out.
    pub const X_METER: Self = Self::meter("x_meter", 8);
    pub const Y_METER: Self = Self::meter("y_meter", 7);
    pub const SCORE: Self = Self {
        name: "score_counter",
        slots: 6,
        first_x: 42.0,
        step: 56.0,
        cell: GlyphCell { ch: 0, scale: 3, size: (56, 98), top: 17, colour: [255, 248, 220, 255] },
    };
    /// The menu's META counter: up to seven digits beside the gem.
    pub const META: Self = Self {
        name: "menu_meta_badge",
        slots: 7,
        first_x: 156.0,
        step: 68.0,
        cell: GlyphCell { ch: 0, scale: 6, size: (68, 168), top: 36, colour: [205, 180, 255, 255] },
    };

    const fn meter(name: &'static str, slots: usize) -> Self {
        Self {
            name,
            slots,
            first_x: 96.0,
            step: 40.0,
            cell: GlyphCell { ch: 0, scale: 3, size: (40, 86), top: 17, colour: [250, 250, 255, 255] },
        }
    }

    pub fn slot_name(&self, slot: usize) -> String {
        format!("{}_glyph{slot}", self.name)
    }

    /// The slot objects, hidden, for a frame at `origin` drawn on `layer`;
    /// each sits one layer above the frame.
    pub fn slot_objects(&self, ctx: &mut Context, origin: (f32, f32), layer: i32, tag: &str) -> Vec<(String, GameObject)> {
        let size = (self.cell.size.0 as f32, self.cell.size.1 as f32);
        let blank = Self::rect_picture(GlyphCell { ch: b' ', ..self.cell }, size);
        (0..self.slots)
            .map(|slot| {
                let name = self.slot_name(slot);
                let mut glyph = GameObject::new_rect(ctx, name.clone(), Some(blank.clone()), size,
                    self.slot_position(origin, slot), vec![tag.into()], (0.0, 0.0), (1.0, 1.0), 0.0);
                glyph.ignore_zoom = true;
                glyph.layer = layer + 1;
                glyph.visible = false;
                (name, glyph)
            })
            .collect()
    }

    /// Shows `text` (one character a slot; the rest hidden) for a frame at
    /// `origin`. Only the shared cells are drawn, so nothing is uploaded once
    /// each character has been seen.
    pub fn show(&self, canvas: &mut Canvas, text: &str, origin: (f32, f32)) {
        let size = (self.cell.size.0 as f32, self.cell.size.1 as f32);
        let mut chars = text.bytes();
        for slot in 0..self.slots {
            let ch = chars.next();
            let Some(glyph) = canvas.get_game_object_mut(&self.slot_name(slot)) else { continue };
            glyph.visible = ch.is_some();
            glyph.position = self.slot_position(origin, slot);
            if let Some(ch) = ch {
                glyph.set_image(Self::rect_picture(GlyphCell { ch, ..self.cell }, size));
            }
        }
    }

    fn slot_position(&self, origin: (f32, f32), slot: usize) -> (f32, f32) {
        (origin.0 + self.first_x + self.step * slot as f32, origin.1)
    }

    fn rect_picture(cell: GlyphCell, size: (f32, f32)) -> Image {
        HudPictures::rect(HudPictures::glyph(cell), size)
    }
}

/// The space oxygen bar: the `oxygen_bar` frame object, a fill quad tinted by
/// the level over it and the label on top, so a falling level moves a quad
/// instead of repainting a picture ten times a second.
pub struct OxygenGauge;

impl OxygenGauge {
    pub const FRAME: &'static str = "oxygen_bar";
    const FILL: &'static str = "oxygen_bar_fill";
    const LABEL: &'static str = "oxygen_bar_label";
    const BORDER: f32 = 2.0;

    /// The fill's colour at `fill` (0 empty, 1 full): green, yellow, then red.
    pub fn colour(fill: f32) -> [u8; 4] {
        let fill = fill.clamp(0.0, 1.0);
        let (from, to, t) = if fill > 0.50 { (C_OXY_MID, C_OXY_FULL, (fill - 0.50) * 2.0) } else { (C_OXY_LOW, C_OXY_MID, fill * 2.0) };
        let mix = |high: u8, low: u8| (f32::from(high) * t + f32::from(low) * (1.0 - t)) as u8;
        [mix(to.0, from.0), mix(to.1, from.1), mix(to.2, from.2), 255]
    }

    pub fn frame_image() -> Image {
        HudPictures::rect(HudPictures::frame(Self::frame_kind()), (OXYGEN_BAR_W, OXYGEN_BAR_H))
    }

    /// The fill and label objects, hidden, for a frame at `origin` on `layer`.
    pub fn parts(ctx: &mut Context, origin: (f32, f32), layer: i32) -> Vec<(String, GameObject)> {
        let label = HudPictures::rect(HudPictures::frame(FrameKind::OxygenLabel { width: OXYGEN_BAR_W as u32, height: OXYGEN_BAR_H as u32 }),
            (OXYGEN_BAR_W, OXYGEN_BAR_H));
        let fill = Image { color: Some(Color(255, 255, 255, 255)), ..HudPictures::rect(quartz::white_pixel(), (1.0, 1.0)) };
        [(Self::FILL, fill, (1.0, 1.0), layer + 1), (Self::LABEL, label, (OXYGEN_BAR_W, OXYGEN_BAR_H), layer + 2)]
            .into_iter()
            .map(|(name, image, size, part_layer)| {
                let mut part = GameObject::new_rect(ctx, name.into(), Some(image), size, origin,
                    vec!["hud".into()], (0.0, 0.0), (1.0, 1.0), 0.0);
                part.ignore_zoom = true;
                part.layer = part_layer;
                part.visible = false;
                (name.to_string(), part)
            })
            .collect()
    }

    /// Shows the gauge at `fill`, or hides all three parts.
    pub fn show(canvas: &mut Canvas, fill: Option<f32>) {
        let visible = fill.is_some();
        let Some(origin) = canvas.get_game_object_mut(Self::FRAME).map(|frame| {
            frame.visible = visible;
            frame.position
        }) else { return };
        if let Some(label) = canvas.get_game_object_mut(Self::LABEL) {
            label.visible = visible;
            label.position = origin;
        }
        let Some(fill_quad) = canvas.get_game_object_mut(Self::FILL) else { return };
        let fill = fill.unwrap_or(0.0).clamp(0.0, 1.0);
        let inner = (OXYGEN_BAR_W - 2.0 * Self::BORDER, OXYGEN_BAR_H - 2.0 * Self::BORDER);
        let filled_w = (inner.0 * fill).floor();
        fill_quad.visible = visible && filled_w >= 1.0;
        fill_quad.position = (origin.0 + Self::BORDER, origin.1 + Self::BORDER);
        fill_quad.size = (filled_w.max(1.0), inner.1);
        let [r, g, b, a] = Self::colour(fill);
        fill_quad.set_image(Image { color: Some(Color(r, g, b, a)), ..HudPictures::rect(quartz::white_pixel(), fill_quad.size) });
    }

    fn frame_kind() -> FrameKind {
        FrameKind::Oxygen { width: OXYGEN_BAR_W as u32, height: OXYGEN_BAR_H as u32 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism::canvas::{Area, Item};
    use prism::drawable::Drawable;

    const W: u32 = 700;
    const H: u32 = 180;

    fn sprite(image: Image, size: (f32, f32), pos: (f32, f32)) -> (GameObject, (f32, f32)) {
        let (mut ctx, _rx) = prism::Context::new();
        let mut g = GameObject::new_rect(&mut ctx, "s".into(), Some(image), size, pos, vec![], (0.0, 0.0), (1.0, 1.0), 0.0);
        g.gravity = 0.0;
        (g, pos)
    }

    /// Draws the sprites in order over a mid-grey backdrop, lit or not.
    fn render(sprites: &[(GameObject, (f32, f32))], lit: bool) -> Vec<u8> {
        let mut r = pollster::block_on(prism::canvas::HeadlessRenderer::new(W, H)).expect("headless renderer");
        let mut items: Vec<(Area, Item)> = Vec::new();
        if lit {
            items.push((Area { offset: (0.0, 0.0), bounds: None }, Item::SetLights {
                ambient_rgb: (1.0, 1.0, 1.0), ambient_strength: 1.0, lights: vec![], occluders: vec![],
            }));
        }
        let grey = Image { color: Some(Color(90, 110, 130, 255)), ..HudPictures::rect(quartz::white_pixel(), (W as f32, H as f32)) };
        let backdrop = sprite(grey, (W as f32, H as f32), (0.0, 0.0));
        for (g, pos) in std::iter::once(&backdrop).chain(sprites) {
            let sized = g.build((W as f32, H as f32), g.request_size());
            items.extend(g.draw(&sized, *pos, (0.0, 0.0, W as f32, H as f32)));
        }
        r.render(items).2
    }

    /// (pixels differing by more than 2 levels, largest difference).
    fn compare(reference: &[u8], built: &[u8]) -> (usize, u8) {
        let mut differing = 0;
        let mut worst = 0u8;
        for (a, b) in reference.chunks(4).zip(built.chunks(4)) {
            let d = a.iter().zip(b).take(3).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
            worst = worst.max(d);
            if d > 2 { differing += 1; }
        }
        (differing, worst)
    }

    fn readout_sprites(readout: Readout, frame: Arc<RgbaImage>, frame_size: (f32, f32), text: &str) -> Vec<(GameObject, (f32, f32))> {
        let origin = (10.0, 10.0);
        let cell_size = (readout.cell.size.0 as f32, readout.cell.size.1 as f32);
        let mut sprites = vec![sprite(HudPictures::rect(frame, frame_size), frame_size, origin)];
        for (slot, ch) in text.bytes().enumerate() {
            let picture = HudPictures::glyph(GlyphCell { ch, ..readout.cell });
            sprites.push(sprite(HudPictures::rect(picture, cell_size), cell_size, readout.slot_position(origin, slot)));
        }
        sprites
    }

    fn assert_same(name: &str, reference: Arc<RgbaImage>, size: (f32, f32), built: &[(GameObject, (f32, f32))]) {
        let single = [sprite(HudPictures::rect(reference, size), size, (10.0, 10.0))];
        for lit in [false, true] {
            let (differing, worst) = compare(&render(&single, lit), &render(built, lit));
            assert_eq!(differing, 0, "{name} (lit {lit}): {differing} pixels differ, worst by {worst}");
        }
    }

    #[test]
    fn meters_built_from_glyphs_look_like_the_one_picture_meters() {
        for x in [-1_234_567.0f32, 0.0, 9_876.0] {
            let text = format!("{:+}", x.round() as i32);
            let built = readout_sprites(Readout::X_METER, HudPictures::frame(FrameKind::XMeter), (420.0, 86.0), &text);
            assert_same("x meter", Arc::new(crate::hud::x_counter_img(x)), (420.0, 86.0), &built);
        }
        let built = readout_sprites(Readout::Y_METER, HudPictures::frame(FrameKind::YMeter), (420.0, 86.0), "-40213");
        assert_same("y meter", Arc::new(crate::hud::y_counter_img(-40_213.0)), (420.0, 86.0), &built);
    }

    #[test]
    fn score_and_meta_built_from_glyphs_look_like_their_pictures() {
        let built = readout_sprites(Readout::SCORE, HudPictures::frame(FrameKind::Score), (420.0, 98.0), "031415");
        assert_same("score", Arc::new(crate::hud::score_counter_img(31_415)), (420.0, 98.0), &built);
        let built = readout_sprites(Readout::META, HudPictures::meta_gem(), (640.0, 168.0), "2718281");
        assert_same("meta", Arc::new(crate::hud::meta_counter_img(2_718_281, true)), (640.0, 168.0), &built);
    }

    #[test]
    fn shared_pictures_are_the_same_arc_for_the_same_content() {
        assert!(Arc::ptr_eq(&HudPictures::hearts(2, 3), &HudPictures::hearts(2, 3)));
        assert!(!Arc::ptr_eq(&HudPictures::hearts(2, 3), &HudPictures::hearts(1, 3)));
        let cell = Readout::X_METER.cell;
        assert!(Arc::ptr_eq(&HudPictures::glyph(GlyphCell { ch: b'7', ..cell }), &HudPictures::glyph(GlyphCell { ch: b'7', ..cell })));
    }

    /// The gauge's label is drawn over the fill instead of being cut into
    /// it, so its 86%-opaque pixels show 14% fill where the picture showed
    /// 14% of whatever was behind the bar; everything else must match.
    #[test]
    fn oxygen_gauge_looks_like_the_oxygen_picture() {
        let size = (OXYGEN_BAR_W, OXYGEN_BAR_H);
        let label = HudPictures::frame(FrameKind::OxygenLabel { width: size.0 as u32, height: size.1 as u32 });
        for fill in [1.0f32, 0.62, 0.3, 0.0] {
            let reference = [sprite(HudPictures::rect(Arc::new(crate::images::oxygen_bar_img(fill, size.0 as u32, size.1 as u32)), size), size, (10.0, 10.0))];
            let filled_w = ((size.0 - 4.0) * fill).floor();
            let [r, g, b, a] = OxygenGauge::colour(fill);
            let mut built = vec![sprite(OxygenGauge::frame_image(), size, (10.0, 10.0))];
            if filled_w >= 1.0 {
                let quad = (filled_w, size.1 - 4.0);
                built.push(sprite(Image { color: Some(Color(r, g, b, a)), ..HudPictures::rect(quartz::white_pixel(), quad) }, quad, (12.0, 12.0)));
            }
            built.push(sprite(HudPictures::rect(label.clone(), size), size, (10.0, 10.0)));
            let (ref_px, built_px) = (render(&reference, false), render(&built, false));
            let mut outside_label = 0;
            let mut worst_in_label = 0u8;
            for (i, (a_px, b_px)) in ref_px.chunks(4).zip(built_px.chunks(4)).enumerate() {
                let (x, y) = ((i as u32 % W).wrapping_sub(10), (i as u32 / W).wrapping_sub(10));
                let d = a_px.iter().zip(b_px).take(3).map(|(p, q)| p.abs_diff(*q)).max().unwrap_or(0);
                let in_label = x < size.0 as u32 && y < size.1 as u32 && label.get_pixel(x, y)[3] > 0;
                if in_label { worst_in_label = worst_in_label.max(d); } else if d > 2 { outside_label += 1; }
            }
            assert_eq!(outside_label, 0, "fill {fill}: {outside_label} pixels outside the label differ");
            assert!(worst_in_label <= 40, "fill {fill}: label pixels differ by up to {worst_in_label}");
            eprintln!("oxygen fill {fill}: label pixels differ by up to {worst_in_label} levels");
        }
    }
}
