//! shop_demos.rs — the UPGRADES page's demo clips.
//!
//! Like the ability videos in Just Cause 3: the selected upgrade plays a short
//! looping clip of real gameplay showing what it does — the same run BEFORE
//! and AFTER buying it (a heart joining the bar, the reach ring widening, a
//! fall caught by a free respawn...). The clips are filmed with the headless
//! driver (`HEADLESS_PERM`, `HEADLESS_SHOW_RING`, `HEADLESS_LABEL`) and live
//! in `assets/upgrade_demos/<upgrade id>.gif`.

use quartz::*;
use std::cell::RefCell;
use std::sync::Arc;

use image::AnimationDecoder;
use web_time::{Duration, Instant};

use crate::constants::*;

/// The panel: where the clip plays (below the SELECT button), and its frame.
pub const DEMO_SIZE: (f32, f32) = (1040.0, 585.0);
pub const DEMO_POS: (f32, f32) = (VW * 0.5 - 520.0, 1545.0);
const DEMO_FPS: f32 = 15.0;
/// Frames one tick may decode to catch up after a slow frame; past this the clip runs late.
const CATCH_UP_FRAMES: u32 = 4;

/// The clip for an upgrade id.
fn demo_bytes(id: &str) -> Option<&'static [u8]> {
    Some(match id {
        "heart" => include_bytes!("../assets/upgrade_demos/heart.gif"),
        "reach" => include_bytes!("../assets/upgrade_demos/reach.gif"),
        "momentum" => include_bytes!("../assets/upgrade_demos/momentum.gif"),
        "magnet" => include_bytes!("../assets/upgrade_demos/magnet.gif"),
        "purse" => include_bytes!("../assets/upgrade_demos/purse.gif"),
        "flareward" => include_bytes!("../assets/upgrade_demos/flareward.gif"),
        "secondwind" => include_bytes!("../assets/upgrade_demos/secondwind.gif"),
        _ => return None,
    })
}

/// The selected upgrade's clip, decoded a frame at a time as it plays.
///
/// The clips were decoded whole and kept, every frame enlarged to the panel: 1.5 GB of pictures
/// (the 20 s FLARE WARD clip alone 733 MB), which made an iPhone's browser reload the page. Now
/// only the frame on show is held, at the clip's own 480x270, drawn to the panel by the GPU with
/// hard pixels, which is how the enlarged frames were made, so the clip looks the same.
struct DemoPlayer {
    id: &'static str,
    bytes: &'static [u8],
    frames: image::Frames<'static>,
    due: Instant,
}

impl DemoPlayer {
    fn start(id: &'static str) -> Option<Self> {
        let bytes = demo_bytes(id)?;
        Some(Self { id, bytes, frames: Self::frames(bytes)?, due: Instant::now() })
    }

    fn frames(bytes: &'static [u8]) -> Option<image::Frames<'static>> {
        let decoder = image::codecs::gif::GifDecoder::new(std::io::Cursor::new(bytes)).ok()?;
        Some(decoder.into_frames())
    }

    /// The frame now due, if one is: decodes every frame that came due since the last (a GIF
    /// frame draws over the one before it), from the top again at the end.
    fn due_frame(&mut self) -> Option<Arc<image::RgbaImage>> {
        let now = Instant::now();
        let step = Duration::from_secs_f32(1.0 / DEMO_FPS);
        let mut shown = None;
        let mut decoded = 0;
        while self.due <= now && decoded < CATCH_UP_FRAMES {
            let frame = match self.frames.next() {
                Some(frame) => frame,
                None => {
                    self.frames = Self::frames(self.bytes)?;
                    self.frames.next()?
                }
            };
            shown = Some(frame.ok()?.into_buffer());
            decoded += 1;
            self.due += step;
        }
        if self.due <= now {
            self.due = now + step;
        }
        let shown = Arc::new(shown?);
        quartz::set_pixel_art(&shown, true);
        Some(shown)
    }
}

thread_local! {
    static PLAYER: RefCell<Option<DemoPlayer>> = const { RefCell::new(None) };
}

/// The panel's objects, for `shop::extend_with_shop`.
pub fn demo_objects(ctx: &mut Context) -> Vec<(String, GameObject)> {
    let pad = 20.0;
    let mut frame = crate::menu_look::glass_obj(ctx, "shop_demo_frame",
        (DEMO_SIZE.0 + pad * 2.0, DEMO_SIZE.1 + pad * 2.0), (DEMO_POS.0 - pad, DEMO_POS.1 - pad),
        crate::menu_look::GLASS_LILAC, true, vec![]);
    frame.visible = false;
    let mut clip = GameObject::new_rect(ctx, "shop_demo".into(), None::<Image>, DEMO_SIZE, DEMO_POS,
        vec![], (0.0, 0.0), (1.0, 1.0), 0.0);
    clip.visible = false;
    vec![("shop_demo_frame".into(), frame), ("shop_demo".into(), clip)]
}

/// Show the selected upgrade's clip on the UPGRADES page; hide it elsewhere.
/// Every shop frame.
pub fn tick_demo(c: &mut Canvas) {
    let on = c.get_bool("menu_in_shop") && c.get_i32("shop_screen") == 1
        && crate::shop::is_upgrade_category(c.get_i32("shop_active_category"));
    let idx = c.get_i32("shop_selected").max(0) as usize;
    let id = crate::profile::PERM_UPGRADES.get(idx).map(|u| u.id).unwrap_or("");
    let frame = PLAYER.with(|player| {
        let mut player = player.borrow_mut();
        if !on || demo_bytes(id).is_none() {
            // Off the page the clip's decoder and frame are let go.
            *player = None;
            return None;
        }
        // A new selection starts its clip from the top.
        if player.as_ref().is_none_or(|playing| playing.id != id) {
            let id = crate::profile::PERM_UPGRADES[idx].id;
            *player = DemoPlayer::start(id);
            if let Some(o) = c.get_game_object_mut("shop_demo") { o.animated_sprite = None; }
        }
        player.as_mut().map(|playing| playing.due_frame())
    });
    let show = frame.is_some();
    for n in ["shop_demo_frame", "shop_demo"] {
        if let Some(o) = c.get_game_object_mut(n) { o.visible = show; }
    }
    if let (Some(Some(picture)), Some(o)) = (frame, c.get_game_object_mut("shop_demo")) {
        o.set_image(Image { recolor: None, shape: ShapeType::Rectangle(0.0, DEMO_SIZE, 0.0), image: picture, color: None });
    }
}
