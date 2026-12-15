use quartz::*;
use std::sync::{Arc, Mutex};

use crate::achievements::*;
use crate::constants::*;
use crate::hud::*;
use crate::hud_pictures::Readout;
use crate::state::*;
use crate::difficulty::ZONE_CYCLE_DISTANCE;

pub fn tick_hud(c: &mut Canvas, st: &Arc<Mutex<State>>) {
    let mut s = st.lock().unwrap();
    let distance = s.distance;
    // Progress through the CURRENT zone. Zones cycle now, so this has to be the
    // remainder — measuring from `zone index * step` only worked while the zone
    // index was pinned to its first (and only) appearance.
    let dist_fill = ((distance % ZONE_CYCLE_DISTANCE) / ZONE_CYCLE_DISTANCE).clamp(0.0, 1.0);
    let coins = s.coin_count;
    let score = s.score;
    let py = s.py;
    let px = s.px;
    let gravity_dir = s.gravity_dir;
    let ticks = s.ticks;

    // In flipped gravity the floor is at y=VH (ceiling is y=0). Negate and
    // shift so 0 = floor (py=VH), positive = going "up" toward ceiling (py→0).
    let display_py = if gravity_dir < 0.0 { VH - py } else { py };

    // Quantize for dirty checks (sign-aware so display refreshes on flip)
    let q_dist_fill = (dist_fill * 1000.0) as u32;
    // Quantize the x/y meters COARSELY.
    //
    // Each refresh rasterises a 420x86 image and uploads it as a new texture,
    // and the player moves at up to 50px a tick — so a 5px bucket changed on
    // essentially every frame, rebuilding and re-uploading both meters
    // continuously for a readout nobody can read that fast anyway. 25px is
    // still finer than the eye tracks on a moving coordinate.
    let q_py        = (display_py / 25.0) as i32 * 25;
    let q_px        = (px / 25.0) as i32 * 25;

    let _dirty_dist    = q_dist_fill     != s.hud_last_dist_fill;
    let dirty_coins    = coins           != s.hud_last_coins;
    let dirty_py       = q_py            != s.hud_last_py;
    let dirty_px       = q_px            != s.hud_last_px;
    let dirty_score    = score           != s.hud_last_score;

    let flip_timer      = s.flip_timer;
    let zero_g_timer    = s.zero_g_timer;
    let score_x2_timer  = s.score_x2_timer;
    let dirty_flip      = flip_timer     != s.hud_last_flip_timer;
    let dirty_zero_g    = zero_g_timer   != s.hud_last_zero_g_timer;
    let dirty_score_x2  = score_x2_timer != s.hud_last_score_x2_timer;
    let prev_flip_timer    = s.hud_last_flip_timer;
    let prev_zero_g_timer  = s.hud_last_zero_g_timer;
    let prev_score_x2_timer = s.hud_last_score_x2_timer;
    s.hud_last_flip_timer      = flip_timer;
    s.hud_last_zero_g_timer    = zero_g_timer;
    s.hud_last_score_x2_timer  = score_x2_timer;

    let previous_coins = s.hud_last_coins;
    let initialized = previous_coins != u32::MAX;
    let coin_gained = initialized && coins > previous_coins;
    if !initialized && coins == 0 {
        s.hud_coin_alpha = 0;
        s.hud_coin_fade_ticks = u32::MAX;
    } else if !initialized || coin_gained {
        s.hud_coin_fade_ticks = 0;
        s.hud_coin_alpha = 255;
    } else {
        s.hud_coin_fade_ticks = s.hud_coin_fade_ticks.saturating_add(1);
        const COIN_HUD_HOLD_TICKS: u32 = 45;
        const COIN_HUD_FADE_TICKS: u32 = 300;
        const COIN_HUD_ALPHA_MIN: u8 = 0;

        let target_alpha = if s.hud_coin_fade_ticks <= COIN_HUD_HOLD_TICKS {
            255
        } else {
            let t = (s.hud_coin_fade_ticks - COIN_HUD_HOLD_TICKS).min(COIN_HUD_FADE_TICKS);
            let k = 1.0 - (t as f32 / COIN_HUD_FADE_TICKS as f32);
            let min_a = COIN_HUD_ALPHA_MIN as f32;
            (min_a + (255.0 - min_a) * k).round() as u8
        };
        s.hud_coin_alpha = target_alpha;
    }
    let coin_alpha = s.hud_coin_alpha;
    let _dirty_alpha = coin_alpha != s.hud_last_coin_alpha;

    // The counter fades with a TINT, not by rebuilding its pixels.
    //
    // The fade runs for 300 ticks — five seconds — and it used to clone a
    // 640x168 image every one of those frames, write all 107,520 pixels' alpha
    // on the CPU, and hand the result to `set_image` as a NEW Arc, which the
    // atlas sees as an unfamiliar texture and uploads. That is roughly 129 MB
    // of texture upload and 32 million pixel writes for ONE coin, and it is why
    // picking one up hitched.
    //
    // It had to work that way because the tint used to REPLACE a sprite's rgb,
    // so it could not dim a multicoloured image. The tint multiplies now (see
    // `image/rectangle.wgsl`), so the alpha is just a tint and the base texture
    // is uploaded once for a given coin count and then left alone.
    if dirty_coins || s.hud_coin_base_img.is_none() {
        s.hud_coin_base_img = Some(std::sync::Arc::new(coin_counter_img(coins)));
    }
    let coin_img = s.hud_coin_base_img.clone();

    // Update tracking
    s.hud_last_dist_fill    = q_dist_fill;
    s.hud_last_coins        = coins;
    s.hud_last_py           = q_py;
    s.hud_last_px           = q_px;
    s.hud_last_score        = score;
    s.hud_last_coin_alpha   = coin_alpha;
    drop(s);

    // Distance progress bar — removed from in-game HUD
    if let Some(obj) = c.get_game_object_mut("dist_bar") {
        obj.visible = false;
    }

    // Coin counter
    if let Some(obj) = c.get_game_object_mut("coin_counter") {
        obj.position = (26.0, 24.0);
        obj.visible = coin_alpha > 0;
        if let Some(img) = coin_img {
            obj.set_image(Image { recolor: None,
                shape: ShapeType::Rectangle(0.0, (640.0, 168.0), 0.0),
                image: img,
                // The fade. Free — no pixels touched, no upload.
                color: Some(Color(255, 255, 255, coin_alpha)),
            });
        }
    }
    // Animated catcoingold icon — show when coin counter is visible, no tint (avoids white box).
    if let Some(obj) = c.get_game_object_mut("coin_icon_anim") {
        obj.visible = coin_alpha > 0;
    }

    // Score counter (top-right). Each readout is a fixed frame plus shared
    // glyph cells, so a moving value uploads nothing (audit G2).
    let score_origin = (VW - 450.0, 40.0);
    if let Some(obj) = c.get_game_object_mut("score_counter") {
        obj.visible = true;
        obj.position = score_origin;
    }
    if dirty_score {
        Readout::SCORE.show(c, &format!("{:06}", score.min(999_999)), score_origin);
    }

    if let Some(obj) = c.get_game_object_mut("momentum_counter") {
        obj.visible = false;
    }

    if let Some(obj) = c.get_game_object_mut("gravity_indicator") {
        obj.visible = false;
    }

    // Y meter
    let y_origin = (30.0, 344.0);
    if let Some(obj) = c.get_game_object_mut("y_meter") {
        obj.visible = true;
        obj.position = y_origin;
    }
    if dirty_py {
        let y_shown = display_py.round().clamp(-999_999.0, 999_999.0) as i32;
        Readout::Y_METER.show(c, &format!("{y_shown:+}"), y_origin);
    }

    // X meter
    let x_origin = (30.0, 442.0);
    if let Some(obj) = c.get_game_object_mut("x_meter") {
        obj.visible = true;
        obj.position = x_origin;
    }
    if dirty_px {
        let x_shown = px.round().clamp(-9_999_999.0, 9_999_999.0) as i32;
        Readout::X_METER.show(c, &format!("{x_shown:+}"), x_origin);
    }

    // Timer HUD bars removed — abilities are indicated by the icons near the scoreboard.
    if let Some(obj) = c.get_game_object_mut("flip_timer")     { obj.visible = false; }
    if let Some(obj) = c.get_game_object_mut("zero_g_timer")   { obj.visible = false; }
    if let Some(obj) = c.get_game_object_mut("score_x2_timer") { obj.visible = false; }

    // Ability icons to the left of the scoreboard.
    for (id, dirty, timer, prev_timer, fps) in [
        ("flip_icon",     dirty_flip,     flip_timer,     prev_flip_timer,     12.0_f32),
        ("zero_g_icon",   dirty_zero_g,   zero_g_timer,   prev_zero_g_timer,    8.0_f32),
        ("score_x2_icon", dirty_score_x2, score_x2_timer, prev_score_x2_timer, 12.0_f32),
    ] {
        if !dirty { continue; }
        if let Some(obj) = c.get_game_object_mut(id) {
            if timer > 0 {
                obj.visible = true;
                if prev_timer == 0 {
                    if let Some(anim) = &mut obj.animated_sprite { anim.reset(); anim.set_fps(fps); }
                }
            } else {
                obj.visible = false;
                if let Some(anim) = &mut obj.animated_sprite { anim.set_fps(0.001); }
            }
        }
    }

    // Achievement toasts: one at a time from the queue, so several unlocks
    // at once are all seen in turn.
    if !toast_active(c) {
        if let Some((title, desc, tier)) = crate::achievements::next_toast() {
            c.set_var("achievement_toast_title", title);
            c.set_var("achievement_toast_desc", desc);
            let (r, g, b) = tier.rgb();
            c.set_var("achievement_toast_rgb", Value::I32(((r as i32) << 16) | ((g as i32) << 8) | b as i32));
            c.set_var(TOAST_ACTIVE_VAR, true);
            c.set_var(TOAST_TICKS_VAR, 0i32);
            c.set_var("achievement_toast_drawn", false);
        }
    }
    let toast_active = toast_active(c);
    let toast_ticks = toast_ticks(c);
    if toast_active && toast_ticks < TOAST_TOTAL_TICKS {
        let panel_w = TOAST_WIDTH;
        let panel_h = TOAST_HEIGHT;
        let target_x = VW * 0.5 - panel_w * 0.5;
        let target_y = 20.0;
        let start_y = -panel_h - 28.0;
        // Slides down, holds, slides back up.
        let out_from = TOAST_TOTAL_TICKS - TOAST_RISE_TICKS;
        let slide_t = if toast_ticks < TOAST_RISE_TICKS {
            toast_ticks as f32 / TOAST_RISE_TICKS as f32
        } else if toast_ticks >= out_from {
            1.0 - (toast_ticks - out_from) as f32 / TOAST_RISE_TICKS as f32
        } else { 1.0 };
        let eased = 1.0 - (1.0 - slide_t.clamp(0.0, 1.0)).powi(3);
        let y = start_y + (target_y - start_y) * eased;

        // The text is drawn once per toast, in its tier's colour.
        if !c.get_bool("achievement_toast_drawn") {
            c.set_var("achievement_toast_drawn", true);
            if let Some(font) = crate::scenes::game::helpers::ui_font() {
                let s = c.base_scale();
                let title = match c.get_var("achievement_toast_title") { Some(Value::Str(v)) => v.clone(), _ => String::new() };
                let desc  = match c.get_var("achievement_toast_desc")  { Some(Value::Str(v)) => v.clone(), _ => String::new() };
                let rgb = c.get_i32("achievement_toast_rgb");
                let tc = Color(((rgb >> 16) & 255) as u8, ((rgb >> 8) & 255) as u8, (rgb & 255) as u8, 255);
                if let Some(obj) = c.get_game_object_mut(TOAST_TITLE_NAME) {
                    obj.set_drawable(Box::new(crate::objects::ui_text_left_spec(&format!("ACHIEVEMENT  \u{2022}  {title}"), &font, 44.0 * s, tc, 1080.0 * s)));
                }
                if let Some(obj) = c.get_game_object_mut(TOAST_DESC_NAME) {
                    obj.set_drawable(Box::new(crate::objects::ui_text_left_spec(&desc, &font, 28.0 * s, Color(210, 220, 235, 230), 1080.0 * s)));
                }
            }
        }

        if let Some(obj) = c.get_game_object_mut(TOAST_PANEL_NAME) {
            obj.position = (target_x, y);
            obj.visible = true;
        }
        if let Some(obj) = c.get_game_object_mut(TOAST_TITLE_NAME) {
            obj.position = (target_x + 40.0, y + 22.0);
            obj.visible = true;
        }
        if let Some(obj) = c.get_game_object_mut(TOAST_DESC_NAME) {
            obj.position = (target_x + 40.0, y + 78.0);
            obj.visible = true;
        }
        if let Some(obj) = c.get_game_object_mut(TOAST_CHECK_NAME) {
            obj.position = (target_x + panel_w - 150.0, y + 34.0);
            obj.visible = true;
        }

        c.set_var(TOAST_TICKS_VAR, toast_ticks.saturating_add(1) as i32);
        if toast_ticks + 1 >= TOAST_TOTAL_TICKS {
            c.set_var(TOAST_ACTIVE_VAR, false);
        }
    } else {
        for name in [
            TOAST_PANEL_NAME,
            TOAST_TITLE_NAME,
            TOAST_DESC_NAME,
            TOAST_CHECK_NAME,
        ] {
            if let Some(obj) = c.get_game_object_mut(name) {
                obj.visible = false;
            }
        }
    }

    // Hide combo flash periodically
    if ticks % 40 == 0 {
        c.run(Action::Hide { target: Target::name("combo_flash") });
    }

    // Zero-G overlay: kept invisible (ZeroG effect shown via ability icon only).
    if let Some(obj) = c.get_game_object_mut("zero_g_overlay") {
        obj.visible = false;
    }
}
