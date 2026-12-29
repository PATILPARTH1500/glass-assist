use crate::render::glass::{
    blend_pixel_premul, circle_path, draw_arc, fill_circle, stroke_circle, Hitbox,
};
use crate::wallpaper::WallpaperCache;
use crate::x11_window::{BALL_D, BALL_GUTTER, BALL_WIN_H, BALL_WIN_W};
use std::f32::consts::PI;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Mask, Paint, Pixmap, Point, RadialGradient,
    SpreadMode, Stroke, Transform,
};

pub struct BallRenderInput {
    pub daily_done: usize,
    pub daily_total: usize,
    pub unread_iphone: usize,
    pub media_playing: bool,
    pub focus_running: bool,
    pub hover: bool,
    pub pressed: bool,
    pub win_rel_x: f32,
    pub win_rel_y: f32,
}

/// Renders the iPhone AssistiveTouch–inspired Liquid Glass Assistive Ball (64px inside 92x92 window).
pub fn render_ball(wp: &WallpaperCache, input: &BallRenderInput) -> (Pixmap, Vec<Hitbox>) {
    let mut pm = Pixmap::new(BALL_WIN_W as u32, BALL_WIN_H as u32).unwrap();
    let cx = BALL_WIN_W as f32 * 0.5;
    let cy = BALL_WIN_H as f32 * 0.5;
    let base_r = BALL_D as f32 * 0.5;
    let r = if input.pressed {
        base_r * 0.93
    } else if input.hover {
        base_r * 1.03
    } else {
        base_r
    };

    // 1. Soft multi-pass ambient sphere shadow
    for (spread, dy, alpha) in [
        (9.5, 4.5, 16u8),
        (6.5, 3.0, 24u8),
        (3.5, 2.0, 32u8),
        (1.5, 1.0, 42u8),
    ] {
        fill_circle(&mut pm, cx, cy + dy, r + spread, [0, 0, 0, alpha]);
    }

    // 2. Clip to sphere & paint live wallpaper refraction (convex spherical lens rim)
    if let Some(sphere) = circle_path(cx, cy, r) {
        if let Some(mut mask) = Mask::new(pm.width(), pm.height()) {
            mask.fill_path(&sphere, FillRule::Winding, true, Transform::identity());
            let pw = pm.width() as usize;
            let ph = pm.height() as usize;
            let mdata = mask.data();
            let dst = pm.data_mut();
            let opacity = if input.hover || input.pressed { 1.0 } else { 0.92 };

            for py in 0..ph {
                let dy = py as f32 - cy;
                for px in 0..pw {
                    let ma = mdata[py * pw + px];
                    if ma == 0 {
                        continue;
                    }
                    let dx = px as f32 - cx;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let rgb = if dist > r - 8.5 {
                        // Spherical convex rim magnification (1.15x)
                        let sx = cx + dx * 1.15;
                        let sy = cy + dy * 1.15;
                        wp.sample_rim(input.win_rel_x + sx, input.win_rel_y + sy)
                            .or_else(|| wp.sample_core(input.win_rel_x + px as f32, input.win_rel_y + py as f32))
                            .unwrap_or([32, 38, 52])
                    } else {
                        wp.sample_core(input.win_rel_x + px as f32, input.win_rel_y + py as f32)
                            .unwrap_or([24, 30, 44])
                    };
                    let idx = (py * pw + px) * 4;
                    let a = ((ma as f32) * opacity).round() as u8;
                    blend_pixel_premul(dst, idx, rgb[0], rgb[1], rgb[2], a);
                }
            }

            // 3. Dark frosted Liquid Glass body glaze (clean iPhone AssistiveTouch housing)
            if let Some(shader) = RadialGradient::new(
                Point::from_xy(cx - 8.0, cy - 10.0),
                Point::from_xy(cx, cy),
                r + 4.0,
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, if input.hover { 72 } else { 54 })),
                    GradientStop::new(0.45, Color::from_rgba8(22, 28, 42, 108)),
                    GradientStop::new(1.0, Color::from_rgba8(10, 14, 24, 162)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            ) {
                let mut paint = Paint::default();
                paint.shader = shader;
                pm.fill_path(&sphere, &paint, FillRule::Winding, Transform::identity(), Some(&mask));
            }

            // 4. Upper curved liquid specular dome reflection
            if let Some(dome_path) = circle_path(cx - 3.0, cy - 15.0, 18.0) {
                if let Some(shader) = RadialGradient::new(
                    Point::from_xy(cx - 3.0, cy - 17.0),
                    Point::from_xy(cx - 3.0, cy - 15.0),
                    18.0,
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, if input.hover { 128 } else { 98 })),
                        GradientStop::new(0.6, Color::from_rgba8(255, 255, 255, 26)),
                        GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let mut paint = Paint::default();
                    paint.shader = shader;
                    pm.fill_path(&dome_path, &paint, FillRule::Winding, Transform::identity(), Some(&mask));
                }
            }

            // 5. Iconic iPhone AssistiveTouch concentric glass rings + luminous center disc
            fill_circle(&mut pm, cx, cy, r * 0.64, [255, 255, 255, 26]);
            stroke_circle(&mut pm, cx, cy, r * 0.64, 1.0, [255, 255, 255, 58]);

            fill_circle(&mut pm, cx, cy, r * 0.45, [255, 255, 255, 50]);
            stroke_circle(&mut pm, cx, cy, r * 0.45, 1.0, [255, 255, 255, 92]);

            // Bright frosted inner AssistiveTouch button core
            if let Some(core_path) = circle_path(cx, cy, r * 0.30) {
                if let Some(shader) = LinearGradient::new(
                    Point::from_xy(cx, cy - r * 0.30),
                    Point::from_xy(cx, cy + r * 0.30),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 238)),
                        GradientStop::new(1.0, Color::from_rgba8(226, 236, 252, 195)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let mut paint = Paint::default();
                    paint.shader = shader;
                    paint.anti_alias = true;
                    pm.fill_path(&core_path, &paint, FillRule::Winding, Transform::identity(), Some(&mask));
                }
            }

            // 6. Subtle perimeter daily progress arc (clean thin emerald rim inside bevel)
            let ring_r = r - 3.6;
            stroke_circle(&mut pm, cx, cy, ring_r, 2.0, [255, 255, 255, 28]);
            if input.daily_total > 0 && input.daily_done > 0 {
                let frac = (input.daily_done as f32 / input.daily_total as f32).clamp(0.0, 1.0);
                let col = if input.focus_running {
                    [96, 200, 255, 245]
                } else {
                    [74, 222, 128, 240]
                };
                draw_arc(&mut pm, cx, cy, ring_r, -PI * 0.5, 2.0 * PI * frac, 2.3, col);
            } else if input.focus_running {
                draw_arc(&mut pm, cx, cy, ring_r, -PI * 0.5, 2.0 * PI, 2.0, [96, 200, 255, 210]);
            }

            // 7. Inner luminous glass bevel stroke
            if let Some(inner) = circle_path(cx, cy, r - 1.0) {
                if let Some(shader) = LinearGradient::new(
                    Point::from_xy(cx - r, cy - r),
                    Point::from_xy(cx + r, cy + r),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 190)),
                        GradientStop::new(0.38, Color::from_rgba8(255, 255, 255, 62)),
                        GradientStop::new(0.76, Color::from_rgba8(255, 255, 255, 22)),
                        GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 96)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let mut paint = Paint::default();
                    paint.shader = shader;
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: 1.4,
                        ..Stroke::default()
                    };
                    pm.stroke_path(&inner, &paint, &stroke, Transform::identity(), Some(&mask));
                }
            }
        }
    }

    // Crisp outer glass rim
    stroke_circle(
        &mut pm,
        cx,
        cy,
        r - 0.3,
        1.0,
        [255, 255, 255, if input.hover { 148 } else { 118 }],
    );

    // Subtle coral unread dot (top-right edge) when iPhone 11 notifications await
    if input.unread_iphone > 0 {
        let dx = cx + r * 0.70;
        let dy = cy - r * 0.70;
        fill_circle(&mut pm, dx, dy, 6.2, [12, 16, 26, 210]);
        fill_circle(&mut pm, dx, dy, 4.6, [255, 92, 92, 255]);
        stroke_circle(&mut pm, dx, dy, 4.6, 0.9, [255, 255, 255, 180]);
    }

    // Subtle emerald indicator dot (bottom-right edge) when Spotify is actively playing
    if input.media_playing {
        let dx = cx + r * 0.72;
        let dy = cy + r * 0.68;
        fill_circle(&mut pm, dx, dy, 5.2, [12, 16, 26, 210]);
        fill_circle(&mut pm, dx, dy, 3.6, [74, 222, 128, 255]);
    }

    let hitboxes = vec![Hitbox::new(
        "orb_main",
        BALL_GUTTER as f32,
        BALL_GUTTER as f32,
        BALL_D as f32,
        BALL_D as f32,
    )];
    (pm, hitboxes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ball_renders_hitboxes_and_non_empty_alpha() {
        let wp = WallpaperCache::empty(1920, 1080);
        let (pm, hits) = render_ball(
            &wp,
            &BallRenderInput {
                daily_done: 3,
                daily_total: 6,
                unread_iphone: 2,
                media_playing: true,
                focus_running: false,
                hover: false,
                pressed: false,
                win_rel_x: 100.0,
                win_rel_y: 100.0,
            },
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, "orb_main");
        let center_a = pm.pixel(BALL_WIN_W as u32 / 2, BALL_WIN_H as u32 / 2).unwrap().alpha();
        assert!(center_a > 200);
        let corner_a = pm.pixel(0, 0).unwrap().alpha();
        assert_eq!(corner_a, 0);
    }
}
