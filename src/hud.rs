use crate::constants::*;
use crate::images::*;

pub fn coin_counter_img(count: u32) -> image::RgbaImage {
    let w = 640;
    let h = 168;
    let mut img = image::RgbaImage::new(w, h);

    let clamped = count.min(999_999);
    let digits = clamped.to_string();
    let scale = 6;
    let digit_w = 9 * scale;
    let digit_step = 68;
    let text_h = 16 * scale;
    let mut dx = 156;
    let dy = ((h - text_h) / 2).max(0);
    for ch in digits.bytes() {
        if ch.is_ascii_digit() {
            draw_digit_7seg(&mut img, dx, dy, scale, (ch - b'0') as u8, [255, 232, 128, 255]);
            dx += digit_step;
        }
        if dx + digit_w >= w {
            break;
        }
    }
    img
}

/// The one-picture readout, kept as the reference `hud_pictures` is tested against.
#[cfg(test)]
pub fn score_counter_img(score: u32) -> image::RgbaImage {
    let w = 420;
    let h = 98;
    let mut img = image::RgbaImage::new(w, h);
    draw_rect(&mut img, 0, 0, w, h, [15, 18, 28, 210]);
    draw_rect(&mut img, 0, 0, w, 2, [255, 205, 120, 255]);
    draw_rect(&mut img, 0, h - 2, w, 2, [255, 205, 120, 255]);
    draw_rect(&mut img, 0, 0, 2, h, [255, 205, 120, 255]);
    draw_rect(&mut img, w - 2, 0, 2, h, [255, 205, 120, 255]);

    let clamped = score.min(999_999);
    let digits = format!("{:06}", clamped);
    let mut dx = 42;
    for ch in digits.bytes() {
        draw_digit_7seg(&mut img, dx, 17, 3, (ch - b'0') as u8, [255, 248, 220, 255]);
        dx += 56;
    }
    img
}

pub fn momentum_counter_img(momentum: f32) -> image::RgbaImage {
    let w = 420;
    let h = 86;
    let mut img = image::RgbaImage::new(w, h);
    draw_rect(&mut img, 0, 0, w, h, [15, 18, 28, 210]);
    draw_rect(&mut img, 0, 0, w, 2, [170, 170, 190, 255]);
    draw_rect(&mut img, 0, h - 2, w, 2, [170, 170, 190, 255]);
    draw_rect(&mut img, 0, 0, 2, h, [170, 170, 190, 255]);
    draw_rect(&mut img, w - 2, 0, 2, h, [170, 170, 190, 255]);

    let m = momentum.clamp(0.0, 999.0).round() as u32;
    let digits = format!("{:03}", m);
    let mut dx = 210;
    for ch in digits.bytes() {
        draw_digit_7seg(&mut img, dx, 17, 3, (ch - b'0') as u8, [250, 250, 255, 255]);
        dx += 56;
    }

    let fill = (momentum / MOMENTUM_CAP).clamp(0.0, 1.0);
    let meter = bar_img(168, 22, fill, 255, 170, 90);
    image::imageops::overlay(&mut img, &meter, 18, 32);
    img
}

/// The one-picture readout, kept as the reference `hud_pictures` is tested against.
#[cfg(test)]
pub fn x_counter_img(x: f32) -> image::RgbaImage {
    let w = 420;
    let h = 86;
    let mut img = image::RgbaImage::new(w, h);
    draw_rect(&mut img, 0, 0, w, h, [15, 18, 28, 210]);
    draw_rect(&mut img, 0, 0, w, 2, [170, 170, 190, 255]);
    draw_rect(&mut img, 0, h - 2, w, 2, [170, 170, 190, 255]);
    draw_rect(&mut img, 0, 0, 2, h, [170, 170, 190, 255]);
    draw_rect(&mut img, w - 2, 0, 2, h, [170, 170, 190, 255]);

    draw_rect(&mut img, 18, 16, 14, 14, [255, 180, 100, 255]);
    draw_rect(&mut img, 46, 16, 14, 14, [255, 180, 100, 255]);
    draw_rect(&mut img, 32, 30, 14, 14, [255, 180, 100, 255]);
    draw_rect(&mut img, 18, 44, 14, 14, [255, 180, 100, 255]);
    draw_rect(&mut img, 46, 44, 14, 14, [255, 180, 100, 255]);

    let x_int = x.round().clamp(-9_999_999.0, 9_999_999.0) as i32;
    let text = format!("{:+}", x_int);
    let mut dx = 96;
    for ch in text.bytes() {
        if ch == b'-' {
            draw_rect(&mut img, dx + 10, 42, 24, 5, [250, 250, 255, 255]);
            dx += 40;
        } else if ch == b'+' {
            draw_rect(&mut img, dx + 10, 42, 24, 5, [250, 250, 255, 255]);
            draw_rect(&mut img, dx + 20, 30, 5, 28, [250, 250, 255, 255]);
            dx += 40;
        } else if ch.is_ascii_digit() {
            draw_digit_7seg(&mut img, dx, 17, 3, (ch - b'0') as u8, [250, 250, 255, 255]);
            dx += 40;
        }
    }
    img
}

/// The one-picture readout, kept as the reference `hud_pictures` is tested against.
#[cfg(test)]
pub fn y_counter_img(y: f32) -> image::RgbaImage {
    let w = 420;
    let h = 86;
    let mut img = image::RgbaImage::new(w, h);
    draw_rect(&mut img, 0, 0, w, h, [15, 18, 28, 210]);
    draw_rect(&mut img, 0, 0, w, 2, [170, 170, 190, 255]);
    draw_rect(&mut img, 0, h - 2, w, 2, [170, 170, 190, 255]);
    draw_rect(&mut img, 0, 0, 2, h, [170, 170, 190, 255]);
    draw_rect(&mut img, w - 2, 0, 2, h, [170, 170, 190, 255]);

    draw_rect(&mut img, 18, 16, 14, 34, [120, 220, 255, 255]);
    draw_rect(&mut img, 32, 16, 14, 17, [120, 220, 255, 255]);
    draw_rect(&mut img, 32, 33, 14, 17, [120, 220, 255, 255]);
    draw_rect(&mut img, 46, 33, 14, 17, [120, 220, 255, 255]);
    draw_rect(&mut img, 46, 50, 14, 17, [120, 220, 255, 255]);

    let y_int = y.round().clamp(-999_999.0, 999_999.0) as i32;
    let text = format!("{:+}", y_int);
    // The same columns as the X counter beside it, so the two rows line up.
    let mut dx = 96;
    for ch in text.bytes() {
        if ch == b'-' {
            draw_rect(&mut img, dx + 10, 42, 24, 5, [250, 250, 255, 255]);
            dx += 40;
        } else if ch == b'+' {
            draw_rect(&mut img, dx + 10, 42, 24, 5, [250, 250, 255, 255]);
            draw_rect(&mut img, dx + 20, 30, 5, 28, [250, 250, 255, 255]);
            dx += 40;
        } else if ch.is_ascii_digit() {
            draw_digit_7seg(&mut img, dx, 17, 3, (ch - b'0') as u8, [250, 250, 255, 255]);
            dx += 40;
        }
    }
    img
}

pub fn gravity_indicator_img(flipped: bool, enabled: bool) -> image::RgbaImage {
    let w = 308;
    let h = 84;
    let mut img = image::RgbaImage::new(w, h);
    draw_rect(&mut img, 0, 0, w, h, [15, 18, 28, 210]);
    draw_rect(&mut img, 0, 0, w, 2, [170, 170, 190, 255]);
    draw_rect(&mut img, 0, h - 2, w, 2, [170, 170, 190, 255]);
    draw_rect(&mut img, 0, 0, 2, h, [170, 170, 190, 255]);
    draw_rect(&mut img, w - 2, 0, 2, h, [170, 170, 190, 255]);

    let active = if enabled { [255, 245, 120, 255] } else { [120, 120, 120, 255] };
    let idle = [40, 45, 58, 220];
    if flipped {
        draw_rect(&mut img, 22, 10, 264, 26, active);
        draw_rect(&mut img, 22, 48, 264, 26, idle);
    } else {
        draw_rect(&mut img, 22, 10, 264, 26, idle);
        draw_rect(&mut img, 22, 48, 264, 26, active);
    }
    img
}

/// Flip timer HUD: shows remaining seconds as a countdown with a depleting bar.
/// `remaining_ticks` is the number of ticks left; `total_ticks` is the max (e.g. 600).
pub fn flip_timer_img(remaining_ticks: u32, total_ticks: u32) -> image::RgbaImage {
    let w = 504u32;
    let h = 118u32;
    let mut img = image::RgbaImage::new(w, h);
    // Background panel
    draw_rect(&mut img, 0, 0, w, h, [15, 18, 28, 220]);
    draw_rect(&mut img, 0, 0, w, 2, [255, 245, 120, 255]);
    draw_rect(&mut img, 0, h - 2, w, 2, [255, 245, 120, 255]);
    draw_rect(&mut img, 0, 0, 2, h, [255, 245, 120, 255]);
    draw_rect(&mut img, w - 2, 0, 2, h, [255, 245, 120, 255]);

    // Gravity flip icon (up arrow)
    draw_rect(&mut img, 30, 42, 6, 28, [255, 245, 120, 255]);
    draw_rect(&mut img, 20, 50, 28, 6, [255, 245, 120, 255]);
    draw_rect(&mut img, 24, 44, 18, 6, [255, 245, 120, 255]);
    draw_rect(&mut img, 30, 38, 6, 6, [255, 245, 120, 255]);

    // Seconds remaining (2 digits, e.g. "10", "09", ...)
    let secs = (remaining_ticks + 59) / 60; // ceil to avoid showing 0 while active
    let secs = secs.min(99);
    let tens = (secs / 10) as u8;
    let ones = (secs % 10) as u8;
    draw_digit_7seg(&mut img, 84, 17, 3, tens, [255, 245, 120, 255]);
    draw_digit_7seg(&mut img, 140, 17, 3, ones, [255, 245, 120, 255]);

    // "S" label
    draw_rect(&mut img, 207, 20, 28, 6, [200, 200, 210, 255]);
    draw_rect(&mut img, 207, 20, 6, 17, [200, 200, 210, 255]);
    draw_rect(&mut img, 207, 37, 28, 6, [200, 200, 210, 255]);
    draw_rect(&mut img, 229, 37, 6, 17, [200, 200, 210, 255]);
    draw_rect(&mut img, 207, 54, 28, 6, [200, 200, 210, 255]);

    // Depleting bar
    let fill = if total_ticks > 0 { remaining_ticks as f32 / total_ticks as f32 } else { 0.0 };
    let bar = bar_img(420, 20, fill, 255, 245, 120);
    image::imageops::overlay(&mut img, &bar, 42, 87);

    img
}

pub fn score_x2_timer_img(remaining_ticks: u32, total_ticks: u32) -> image::RgbaImage {
    let w = 504u32;
    let h = 118u32;
    let mut img = image::RgbaImage::new(w, h);
    // Background panel
    draw_rect(&mut img, 0, 0, w, h, [15, 18, 28, 220]);
    draw_rect(&mut img, 0, 0, w, 2, [120, 255, 160, 255]);
    draw_rect(&mut img, 0, h - 2, w, 2, [120, 255, 160, 255]);
    draw_rect(&mut img, 0, 0, 2, h, [120, 255, 160, 255]);
    draw_rect(&mut img, w - 2, 0, 2, h, [120, 255, 160, 255]);

    // "2X" icon
    draw_rect(&mut img, 20, 18, 16, 6, [120, 255, 160, 255]);
    draw_rect(&mut img, 32, 24, 6, 12, [120, 255, 160, 255]);
    draw_rect(&mut img, 20, 36, 18, 6, [120, 255, 160, 255]);
    draw_rect(&mut img, 20, 42, 6, 12, [120, 255, 160, 255]);
    draw_rect(&mut img, 20, 54, 18, 6, [120, 255, 160, 255]);
    // X
    for i in 0u32..18 {
        img.put_pixel(52 + i, 18 + i, image::Rgba([120, 255, 160, 255]));
        img.put_pixel(52 + i, 70 - i - 1, image::Rgba([120, 255, 160, 255]));
        if i > 0 && i < 17 {
            img.put_pixel(53 + i, 18 + i, image::Rgba([120, 255, 160, 255]));
            img.put_pixel(53 + i, 70 - i - 1, image::Rgba([120, 255, 160, 255]));
        }
    }

    // Seconds remaining
    let secs = (remaining_ticks + 59) / 60;
    let secs = secs.min(99);
    let tens = (secs / 10) as u8;
    let ones = (secs % 10) as u8;
    draw_digit_7seg(&mut img, 98, 17, 3, tens, [120, 255, 160, 255]);
    draw_digit_7seg(&mut img, 154, 17, 3, ones, [120, 255, 160, 255]);

    // "S" label
    draw_rect(&mut img, 220, 20, 28, 6, [200, 200, 210, 255]);
    draw_rect(&mut img, 220, 20, 6, 17, [200, 200, 210, 255]);
    draw_rect(&mut img, 220, 37, 28, 6, [200, 200, 210, 255]);
    draw_rect(&mut img, 242, 37, 6, 17, [200, 200, 210, 255]);
    draw_rect(&mut img, 220, 54, 28, 6, [200, 200, 210, 255]);

    // Depleting bar
    let fill = if total_ticks > 0 { remaining_ticks as f32 / total_ticks as f32 } else { 0.0 };
    let bar = bar_img(420, 20, fill, 120, 255, 160);
    image::imageops::overlay(&mut img, &bar, 42, 87);

    img
}

/// The META counter, in the coin counter's style (the same seven-segment
/// digits), in violet beside a glowing faceted gem: META is the currency the
/// shop spends, and it is shown as prominently as coins are in a run.
pub fn meta_counter_img(count: u64, with_digits: bool) -> image::RgbaImage {
    let (w, h) = (640u32, 168u32);
    let mut img = image::RgbaImage::new(w, h);
    // The gem: a faceted diamond with a soft glow round it.
    let (gx, gy, gr) = (74.0f32, h as f32 * 0.5, 50.0f32);
    for y in 0..h { for x in 0..150u32 {
        let (dx, dy) = (x as f32 - gx, y as f32 - gy);
        // Diamond: |x|/r + |y|/(1.25r) <= 1, the top a little flatter.
        let rx = dx.abs() / gr;
        let ry = if dy < 0.0 { -dy / (gr * 0.7) } else { dy / (gr * 1.15) };
        let d = rx + ry;
        let glow = ((1.6 - d) / 0.6).clamp(0.0, 1.0).powi(2) * 0.55;
        let mut c = [150.0f32, 110.0, 255.0];
        let mut a = glow;
        if d <= 1.0 {
            // Facets: lighter on the upper left, darker lower right, a bright
            // line across the girdle.
            let shade = if dy < 0.0 { if dx < 0.0 { 1.0 } else { 0.82 } } else if dx < 0.0 { 0.68 } else { 0.52 };
            c = [190.0 * shade + 40.0, 160.0 * shade + 30.0, 255.0 * shade.max(0.75)];
            if dy.abs() < 3.0 { c = [235.0, 225.0, 255.0]; }
            if d > 0.9 { c = [245.0, 235.0, 255.0]; }
            a = 1.0;
        }
        if a > 0.01 {
            img.put_pixel(x, y, image::Rgba([c[0].min(255.0) as u8, c[1].min(255.0) as u8, c[2].min(255.0) as u8, (a * 255.0) as u8]));
        }
    }}
    if !with_digits { return img; }
    let digits = count.min(9_999_999).to_string();
    let scale = 6;
    let digit_w = 9 * scale;
    let digit_step = 68;
    let text_h = 16 * scale;
    let mut dx = 156;
    let dy = ((h - text_h) / 2).max(0);
    for ch in digits.bytes() {
        if dx + digit_w >= w { break; }
        draw_digit_7seg(&mut img, dx, dy, scale, ch - b'0', [205, 180, 255, 255]);
        dx += digit_step;
    }
    img
}
