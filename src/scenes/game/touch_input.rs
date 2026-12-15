//! touch_input.rs — the run's fingers on a touch screen, each followed by its own id.
//!
//! * Right half: hold to swing (`mouse_left_held`), and hold to begin a run.
//! * Left half: the equipped ability. Momentum Burst and Alternating Swing go
//!   off the moment a thumb lands there. Omni Boost aims with a drag from
//!   wherever the thumb lands and fires as it lifts; a lift inside the dead
//!   zone spends nothing.
//! * The pause glyph, bottom-left, keeps its own tap (`build_scene`).
//!
//! The engine also hands every finger to the mouse callbacks as one pointer,
//! which cannot tell two thumbs apart: lifting the ability thumb let go of the
//! swing. A mouse press with no finger down is a real mouse (a computer run
//! with `BSG_TOUCH=1`, a browser emulating a phone) and counts as one finger.

use std::sync::{Mutex, MutexGuard, PoisonError};

use quartz::{Canvas, MouseButton, TouchPhase, Value};

use super::abilities::AbilityTouch;
use crate::constants::{mobile_controls_enabled, mobile_swing_zone_contains, point_in_rect, PAUSE_TOUCH_BTN};

/// What a finger does for as long as it stays down, decided where it landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchZone {
    Pause,
    Swing,
    Ability,
}

impl TouchZone {
    /// `at` in virtual units (the swing half); `unzoomed` for the pause glyph,
    /// which is drawn `ignore_zoom`.
    pub fn of(at: (f32, f32), unzoomed: (f32, f32)) -> Self {
        if point_in_rect(unzoomed.0, unzoomed.1, PAUSE_TOUCH_BTN) {
            Self::Pause
        } else if mobile_swing_zone_contains(at.0, at.1) {
            Self::Swing
        } else {
            Self::Ability
        }
    }
}

/// What the equipped ability does with a thumb on the left half right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbilityUse {
    /// Nothing equipped, nothing to spend, or a prompt owns the screen.
    Off,
    Fire,
    Aim,
}

/// A thumb aiming Omni Boost: where it landed and where it is now (unzoomed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AimDrag {
    pub finger: u64,
    pub anchor: (f32, f32),
    pub at: (f32, f32),
}

impl AimDrag {
    /// Screen px the thumb must travel before a lift fires: under it, a lift
    /// is a change of mind and spends no charge.
    pub const DEADZONE: f32 = 50.0;

    /// Where the boost goes, once the drag has left the dead zone.
    pub fn direction(&self) -> Option<(f32, f32)> {
        let (dx, dy) = (self.at.0 - self.anchor.0, self.at.1 - self.anchor.1);
        (dx.hypot(dy) >= Self::DEADZONE).then_some((dx, dy))
    }
}

/// What a finger coming down asks of the game.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Ignored,
    Swing,
    Fire,
    Aim(AimDrag),
}

/// What a finger lifting asks of the game.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lift {
    /// The last swing finger is up: let go of the rope.
    pub swing_released: bool,
    /// The aiming thumb is up (fire `boost` if it was far enough).
    pub aim_ended: bool,
    pub boost: Option<(f32, f32)>,
}

/// The fingers down now, by role.
#[derive(Debug, Default)]
pub struct Fingers {
    swing: Vec<u64>,
    aim: Option<AimDrag>,
}

impl Fingers {
    /// The id a real mouse button goes by.
    pub const MOUSE: u64 = u64::MAX;

    const fn new() -> Self {
        Self { swing: Vec::new(), aim: None }
    }

    fn shared() -> MutexGuard<'static, Self> {
        static FINGERS: Mutex<Fingers> = Mutex::new(Fingers::new());
        FINGERS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn press(&mut self, finger: u64, zone: TouchZone, ability: AbilityUse, at: (f32, f32)) -> Press {
        match (zone, ability) {
            (TouchZone::Swing, _) => {
                if !self.swing.contains(&finger) {
                    self.swing.push(finger);
                }
                Press::Swing
            }
            (TouchZone::Ability, AbilityUse::Fire) => Press::Fire,
            (TouchZone::Ability, AbilityUse::Aim) if self.aim.is_none() => {
                let drag = AimDrag { finger, anchor: at, at };
                self.aim = Some(drag);
                Press::Aim(drag)
            }
            _ => Press::Ignored,
        }
    }

    /// The aim after `finger` moved, if it is the aiming thumb.
    pub fn drag(&mut self, finger: u64, at: (f32, f32)) -> Option<AimDrag> {
        let drag = self.aim.as_mut().filter(|drag| drag.finger == finger)?;
        drag.at = at;
        Some(*drag)
    }

    pub fn lift(&mut self, finger: u64, at: (f32, f32)) -> Lift {
        let mut lift = Lift::default();
        if let Some(index) = self.swing.iter().position(|&held| held == finger) {
            self.swing.remove(index);
            lift.swing_released = self.swing.is_empty();
        }
        if let Some(mut drag) = self.aim.filter(|drag| drag.finger == finger) {
            drag.at = at;
            self.aim = None;
            lift.aim_ended = true;
            lift.boost = drag.direction();
        }
        lift
    }

    /// Drop fingers the screen no longer has, whose lift never arrived.
    pub fn forget_lost(&mut self, is_down: impl Fn(u64) -> bool) {
        self.swing.retain(|&finger| finger == Self::MOUSE || is_down(finger));
        if self.aim.is_some_and(|drag| drag.finger != Self::MOUSE && !is_down(drag.finger)) {
            self.aim = None;
        }
    }

    pub fn is_swinging(&self) -> bool {
        !self.swing.is_empty()
    }

    fn is_mouse_down(&self) -> bool {
        self.swing.contains(&Self::MOUSE) || self.aim.is_some_and(|drag| drag.finger == Self::MOUSE)
    }
}

/// The game's hookup of `Fingers` to the canvas.
pub struct TouchInput;

impl TouchInput {
    /// Follow fingers (and a mouse standing in for one) from app start, once.
    pub fn register(canvas: &mut Canvas) {
        if canvas.get_bool("touch_input_registered") { return; }
        canvas.set_var("touch_input_registered", true);
        canvas.on_touch(|c, finger, phase, at| {
            if !mobile_controls_enabled() { return; }
            match phase {
                TouchPhase::Started => Self::finger_down(c, finger, at),
                TouchPhase::Moved => Self::finger_moved(c, finger, at),
                TouchPhase::Ended | TouchPhase::Cancelled => Self::finger_up(c, finger, at),
            }
        });
        canvas.on_mouse_press(|c, button, at| {
            if button == MouseButton::Left && mobile_controls_enabled() && c.touches().is_empty() {
                Self::finger_down(c, Fingers::MOUSE, at);
            }
        });
        canvas.on_mouse_move(|c, at| {
            if mobile_controls_enabled() && Fingers::shared().is_mouse_down() {
                Self::finger_moved(c, Fingers::MOUSE, at);
            }
        });
        canvas.on_mouse_release(|c, button, at| {
            if button == MouseButton::Left && mobile_controls_enabled() {
                Self::finger_up(c, Fingers::MOUSE, at);
            }
        });
    }

    /// The words for "hold to swing", as the prompts put them.
    pub fn hold_words() -> &'static str {
        if mobile_controls_enabled() { "HOLD THE RIGHT SIDE" } else { "HOLD SPACE" }
    }

    fn finger_down(canvas: &mut Canvas, finger: u64, at: (f32, f32)) {
        if !canvas.is_scene("game") || matches!(canvas.get_var("pause_menu_open"), Some(Value::Bool(true))) { return; }
        let unzoomed = canvas.input_to_unzoomed(at);
        let zone = TouchZone::of(at, unzoomed);
        let ability = AbilityTouch::use_now(canvas);
        let press = {
            let mut fingers = Fingers::shared();
            let live = canvas.touches();
            fingers.forget_lost(|id| live.contains_key(&id));
            fingers.press(finger, zone, ability, unzoomed)
        };
        match press {
            Press::Swing => canvas.set_var("mouse_left_held", true),
            Press::Fire => AbilityTouch::fire_now(canvas, None),
            Press::Aim(drag) => AbilityTouch::show_aim(canvas, Some(drag)),
            Press::Ignored => {}
        }
    }

    fn finger_moved(canvas: &mut Canvas, finger: u64, at: (f32, f32)) {
        let unzoomed = canvas.input_to_unzoomed(at);
        let drag = Fingers::shared().drag(finger, unzoomed);
        if drag.is_some() && canvas.is_scene("game") {
            AbilityTouch::show_aim(canvas, drag);
        }
    }

    fn finger_up(canvas: &mut Canvas, finger: u64, at: (f32, f32)) {
        let unzoomed = canvas.input_to_unzoomed(at);
        let lift = Fingers::shared().lift(finger, unzoomed);
        if lift.swing_released {
            canvas.set_var("mouse_left_held", false);
        }
        if lift.aim_ended {
            AbilityTouch::show_aim(canvas, None);
            if let Some(direction) = lift.boost {
                AbilityTouch::fire_now(canvas, Some(direction));
            }
        }
    }

    /// Whether a finger is holding the swing (the headless touch check reads it).
    pub fn is_swinging() -> bool {
        Fingers::shared().is_swinging()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{VH, VW};

    const RIGHT: (f32, f32) = (VW * 0.8, VH * 0.5);
    const LEFT: (f32, f32) = (VW * 0.2, VH * 0.4);

    #[test]
    fn the_halves_and_the_pause_glyph_each_claim_their_own_touches() {
        assert_eq!(TouchZone::of(RIGHT, RIGHT), TouchZone::Swing);
        assert_eq!(TouchZone::of(LEFT, LEFT), TouchZone::Ability);
        let glyph = (PAUSE_TOUCH_BTN.0 + 20.0, PAUSE_TOUCH_BTN.1 + 20.0);
        assert_eq!(TouchZone::of(glyph, glyph), TouchZone::Pause, "the pause glyph is not an ability tap");
    }

    #[test]
    fn a_thumb_tapping_the_ability_never_lets_go_of_the_swing() {
        let mut fingers = Fingers::new();
        assert_eq!(fingers.press(1, TouchZone::Swing, AbilityUse::Fire, RIGHT), Press::Swing);
        assert_eq!(fingers.press(2, TouchZone::Ability, AbilityUse::Fire, LEFT), Press::Fire);
        assert_eq!(fingers.lift(2, LEFT), Lift::default(), "the ability thumb's lift releases nothing");
        assert!(fingers.is_swinging());
        assert!(fingers.lift(1, RIGHT).swing_released);
        assert!(!fingers.is_swinging());
    }

    #[test]
    fn the_swing_holds_until_the_last_swing_finger_lifts() {
        let mut fingers = Fingers::new();
        fingers.press(1, TouchZone::Swing, AbilityUse::Off, RIGHT);
        fingers.press(2, TouchZone::Swing, AbilityUse::Off, RIGHT);
        assert!(!fingers.lift(1, RIGHT).swing_released);
        assert!(fingers.lift(2, RIGHT).swing_released);
    }

    #[test]
    fn omni_fires_toward_the_drag_and_a_short_drag_spends_nothing() {
        let mut fingers = Fingers::new();
        assert!(matches!(fingers.press(3, TouchZone::Ability, AbilityUse::Aim, LEFT), Press::Aim(_)));
        assert_eq!(fingers.press(4, TouchZone::Ability, AbilityUse::Aim, LEFT), Press::Ignored, "one aim at a time");
        let up_right = (LEFT.0 + 120.0, LEFT.1 - 90.0);
        assert!(fingers.drag(3, up_right).is_some_and(|drag| drag.direction().is_some()));
        assert_eq!(fingers.drag(4, up_right), None, "only the aiming thumb steers");
        let lift = fingers.lift(3, up_right);
        assert!(lift.aim_ended);
        assert_eq!(lift.boost, Some((120.0, -90.0)));

        fingers.press(5, TouchZone::Ability, AbilityUse::Aim, LEFT);
        let lift = fingers.lift(5, (LEFT.0 + 20.0, LEFT.1));
        assert!(lift.aim_ended && lift.boost.is_none(), "a lift inside the dead zone cancels");
    }

    #[test]
    fn a_left_thumb_with_nothing_to_spend_does_nothing() {
        let mut fingers = Fingers::new();
        assert_eq!(fingers.press(1, TouchZone::Ability, AbilityUse::Off, LEFT), Press::Ignored);
        assert_eq!(fingers.press(2, TouchZone::Pause, AbilityUse::Fire, LEFT), Press::Ignored);
        assert!(!fingers.is_swinging());
    }

    #[test]
    fn a_finger_whose_lift_was_lost_stops_holding_the_swing() {
        let mut fingers = Fingers::new();
        fingers.press(7, TouchZone::Swing, AbilityUse::Off, RIGHT);
        fingers.press(Fingers::MOUSE, TouchZone::Swing, AbilityUse::Off, RIGHT);
        fingers.press(8, TouchZone::Ability, AbilityUse::Aim, LEFT);
        fingers.forget_lost(|_| false);
        assert_eq!(fingers.swing, vec![Fingers::MOUSE], "the mouse has no finger to lose");
        assert_eq!(fingers.aim, None);
    }
}
