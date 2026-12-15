//! `HEADLESS_MARK_GAUGE=1`: how far the camera-placed marks sit from where this frame's camera
//! puts them, in virtual screen px. Printed as one `mark-gauge:` report at the end.
//!
//! After each drawn tick every mark `PostStep::place_from_camera` sets (boss and generator
//! arrows, comet warnings, the second-wind pop, the hangar's back layer and screens) is placed
//! again twice: once with the previous frame's camera, as the marks were placed before the
//! after-camera hook (`before`), and once with this frame's (`after`, which must be 0). The warp
//! overlay follows the ball, not the camera, so its `before` is the ball's own move that frame.

use quartz::{Camera, Canvas};

use crate::scenes::game::post_step::PostStep;

/// One mark's worst and summed miss, and how many frames showed it.
#[derive(Default, Clone, Copy)]
struct Miss {
    frames: u32,
    before_worst: f32,
    before_sum: f32,
    after_worst: f32,
}

impl Miss {
    fn add(&mut self, before: f32, after: f32) {
        self.frames += 1;
        self.before_worst = self.before_worst.max(before);
        self.before_sum += before;
        self.after_worst = self.after_worst.max(after);
    }
}

/// The running gauge: each mark's misses, the last frame's camera and ball.
pub(super) struct MarkGauge {
    marks: Vec<(&'static str, Miss)>,
    last_camera: Option<Camera>,
    last_ball: Option<(f32, f32)>,
}

impl MarkGauge {
    /// The mark ids measured; a pooled id stands for its first copy.
    const MARKS: [&'static str; 6] = ["boss_off_arrow", "gen_arrow_0", "sw_pop_heart", "hangar_back_0", "hangar_screen_0", "comet_warn_0"];

    pub(super) fn from_env() -> Option<Self> {
        std::env::var("HEADLESS_MARK_GAUGE").ok()?;
        let marks = Self::MARKS.iter().map(|&id| (id, Miss::default())).chain(std::iter::once(("warp_flash", Miss::default()))).collect();
        Some(Self { marks, last_camera: None, last_ball: None })
    }

    /// Where `id` is drawn this frame, virtual screen px: a HUD mark's own spot, a world mark's
    /// spot through this frame's camera.
    fn drawn(canvas: &Canvas, id: &str) -> Option<(f32, f32)> {
        let mark = canvas.get_game_object(id).filter(|mark| mark.visible)?;
        if mark.ignore_zoom || mark.screen_pin.is_some() {
            return Some(mark.position);
        }
        Some(canvas.world_to_drawn_screen(mark.position))
    }

    fn drawn_all(canvas: &Canvas) -> Vec<Option<(f32, f32)>> {
        Self::MARKS.iter().map(|id| Self::drawn(canvas, id)).collect()
    }

    fn apart(first: Option<(f32, f32)>, second: Option<(f32, f32)>) -> Option<f32> {
        let (first, second) = (first?, second?);
        Some((first.0 - second.0).hypot(first.1 - second.1))
    }

    /// Read after a drawn tick.
    pub(super) fn sample(&mut self, canvas: &mut Canvas) {
        let now_camera = canvas.camera().cloned();
        let placed = Self::drawn_all(canvas);
        let ball = canvas.get_game_object("player").map(|body| (body.position.0 + body.size.0 * 0.5, body.position.1 + body.size.1 * 0.5));
        if let (Some(last), Some(now)) = (self.last_camera.clone(), now_camera.clone()) {
            let with_last = Self::placed_with(canvas, last, &now);
            PostStep::place_from_camera(canvas);
            let again = Self::drawn_all(canvas);
            for (index, slot) in self.marks.iter_mut().take(Self::MARKS.len()).enumerate() {
                if let (Some(before), Some(after)) = (Self::apart(with_last[index], placed[index]), Self::apart(again[index], placed[index])) {
                    slot.1.add(before, after);
                }
            }
            self.sample_warp(canvas, ball);
        }
        self.last_camera = now_camera;
        self.last_ball = ball;
    }

    /// The marks placed with `last` as the camera, read through `now` (as the frame draws them).
    fn placed_with(canvas: &mut Canvas, last: Camera, now: &Camera) -> Vec<Option<(f32, f32)>> {
        if let Some(camera) = canvas.camera_mut() {
            *camera = last;
        }
        PostStep::place_from_camera(canvas);
        if let Some(camera) = canvas.camera_mut() {
            *camera = now.clone();
        }
        Self::drawn_all(canvas)
    }

    /// The warp overlay's middle against the ball's, and the ball's move this frame (its trail
    /// when centred from the ball before the step).
    fn sample_warp(&mut self, canvas: &Canvas, ball: Option<(f32, f32)>) {
        let Some(warp) = canvas.get_game_object("warp_flash").filter(|warp| warp.visible) else { return };
        let (Some(ball), Some(last_ball)) = (ball, self.last_ball) else { return };
        let middle = (warp.position.0 + warp.size.0 * 0.5, warp.position.1 + warp.size.1 * 0.5);
        let on_screen = |point: (f32, f32)| canvas.world_to_drawn_screen(point);
        let after = Self::apart(Some(on_screen(middle)), Some(on_screen(ball))).unwrap_or(0.0);
        let before = Self::apart(Some(on_screen(last_ball)), Some(on_screen(ball))).unwrap_or(0.0);
        if let Some(slot) = self.marks.iter_mut().find(|(id, _)| *id == "warp_flash") {
            slot.1.add(before, after);
        }
    }

    pub(super) fn report(&self) -> String {
        let lines: Vec<String> = self.marks.iter().map(|(id, miss)| {
            let mean = if miss.frames == 0 { 0.0 } else { miss.before_sum / miss.frames as f32 };
            format!("mark-gauge: {id:<16} frames {:>5}  before worst {:>7.2} px mean {:>6.2} px  after worst {:.3} px", miss.frames, miss.before_worst, mean, miss.after_worst)
        }).collect();
        lines.join("\n")
    }
}
