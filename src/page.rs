//! What the web page tells the game about the screen.

use wasm_bindgen::prelude::wasm_bindgen;

/// The page's screen, as the page measures it.
#[wasm_bindgen]
pub struct PageScreen;

#[wasm_bindgen]
impl PageScreen {
    /// The screen's safe-area insets, physical pixels (CSS `env(safe-area-inset-*)` times
    /// `devicePixelRatio`). The page calls it on load and on every resize; the HUD, menus and
    /// touch controls keep clear of them from the next frame, and the world still draws under them.
    pub fn receive_insets(top: f32, right: f32, bottom: f32, left: f32) {
        ramp::SafeAreaInsets::set_physical(top, left, bottom, right);
    }
}

#[wasm_bindgen(inline_js = r#"
export function primary_pointer_is_coarse() { return globalThis.matchMedia?.("(pointer: coarse)").matches ?? false; }
"#)]
extern "C" {
    fn primary_pointer_is_coarse() -> bool;
}

/// Whether the page is played with a finger: a phone or tablet browser gets the touch controls
/// Android has, and a computer keeps the keyboard and mouse ones. Read once, at the first ask.
pub struct TouchScreen;

impl TouchScreen {
    pub fn is_primary() -> bool {
        static IS_TOUCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *IS_TOUCH.get_or_init(primary_pointer_is_coarse)
    }
}
