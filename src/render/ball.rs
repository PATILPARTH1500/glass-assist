use crate::render::glass::{
    blend_pixel_premul, circle_path, draw_arc, fill_circle, glass_style, is_shell_enabled,
    stroke_circle, Hitbox, MUELLE_LENS_BEVEL, MUELLE_LENS_COATING, MUELLE_RIM_STOPS,
};
use crate::state::GlassStyle;
use crate::wallpaper::WallpaperCache;
use crate::x11_window::{BALL_D, BALL_GUTTER, BALL_WIN_H, BALL_WIN_W};
use std::f32::consts::PI;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Mask, Paint, Pixmap, Point, SpreadMode, Stroke,
    Transform,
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

/// Renders a clean Frosted White Blur iPhone AssistiveTouch ball (64px inside 92x92 window).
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

    let draw_shell = is_shell_enabled();

    if draw_shell {
        // 1. Soft neutral drop shadow
        for (spread, dy, alpha) in [
            (8.5, 4.0, 12u8),
            (5.5, 2.5, 18u8),
            (3.0, 1.5, 24u8),
            (1.0, 1.0, 30u8),
        ] {
            fill_circle(&mut pm, cx, cy + dy, r + spread, [15, 23, 42, alpha]);
        }

        // 2. Smooth live blurred wallpaper inside sphere (no liquid lens distortion)
        if let Some(sphere) = circle_path(cx, cy, r) {
            if let Some(mut mask) = Mask::new(pm.width(), pm.height()) {
                mask.fill_path(&sphere, FillRule::Winding, true, Transform::identity());
                let pw = pm.width() as usize;
                let ph = pm.height() as usize;
                let mdata = mask.data();
                let dst = pm.data_mut();
                let opacity = if input.hover || input.pressed { 1.0 } else { 0.94 };

                for py in 0..ph {
                    for px in 0..pw {
                        let ma = mdata[py * pw + px];
                        if ma == 0 {
                            continue;
                        }
                        let rgb = wp
                            .sample_core(input.win_rel_x + px as f32, input.win_rel_y + py as f32)
                            .unwrap_or([236, 240, 246]);
                        let idx = (py * pw + px) * 4;
                        let a = ((ma as f32) * opacity).round() as u8;
                        blend_pixel_premul(dst, idx, rgb[0], rgb[1], rgb[2], a);
                    }
                }
            }
        }

        // 3. Active theme fill (Frosted White matte OR Muelle crystal LiquidGlass)
        if glass_style() == GlassStyle::MuelleGlass {
            fill_circle(
                &mut pm,
                cx,
                cy,
                r,
                [246, 250, 255, if input.hover { 132 } else { 112 }],
            );
            if let Some(sphere) = circle_path(cx, cy, r) {
                if let Some(coating) = LinearGradient::new(
                    Point::from_xy(cx, cy - r),
                    Point::from_xy(cx, cy + r),
                    MUELLE_LENS_COATING
                        .iter()
                        .map(|&(pos, c)| {
                            GradientStop::new(pos, Color::from_rgba8(c[0], c[1], c[2], c[3]))
                        })
                        .collect(),
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let mut paint = Paint::default();
                    paint.shader = coating;
                    paint.anti_alias = true;
                    pm.fill_path(&sphere, &paint, FillRule::Winding, Transform::identity(), None);
                }
                if let Some(sheen) = LinearGradient::new(
                    Point::from_xy(cx, cy - r),
                    Point::from_xy(cx, cy - r * 0.45),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 84)),
                        GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let mut paint = Paint::default();
                    paint.shader = sheen;
                    paint.anti_alias = true;
                    pm.fill_path(&sphere, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        } else {
            fill_circle(
                &mut pm,
                cx,
                cy,
                r,
                [255, 255, 255, if input.hover { 226 } else { 206 }],
            );
        }
    }

    // 4. Clean iPhone AssistiveTouch concentric rings + crisp white center button
    fill_circle(&mut pm, cx, cy, r * 0.65, [15, 23, 42, 16]);
    stroke_circle(&mut pm, cx, cy, r * 0.65, 1.0, [15, 23, 42, 26]);

    fill_circle(&mut pm, cx, cy, r * 0.46, [15, 23, 42, 24]);
    stroke_circle(&mut pm, cx, cy, r * 0.46, 1.0, [15, 23, 42, 34]);

    fill_circle(&mut pm, cx, cy, r * 0.30, [255, 255, 255, 252]);
    stroke_circle(&mut pm, cx, cy, r * 0.30, 1.0, [15, 23, 42, 42]);

    // 5. Crisp perimeter daily progress arc
    let ring_r = r - 3.6;
    stroke_circle(&mut pm, cx, cy, ring_r, 2.0, [15, 23, 42, 22]);
    if input.daily_total > 0 && input.daily_done > 0 {
        let frac = (input.daily_done as f32 / input.daily_total as f32).clamp(0.0, 1.0);
        let col = if input.focus_running {
            [2, 132, 199, 245]
        } else {
            [22, 163, 74, 245]
        };
        draw_arc(&mut pm, cx, cy, ring_r, -PI * 0.5, 2.0 * PI * frac, 2.4, col);
    } else if input.focus_running {
        draw_arc(&mut pm, cx, cy, ring_r, -PI * 0.5, 2.0 * PI, 2.0, [2, 132, 199, 225]);
    }

    if draw_shell {
        if glass_style() == GlassStyle::MuelleGlass {
            // Muelle inner refractive bevel + diagonal specular rim
            if let Some(bevel_circle) = circle_path(cx, cy, (r - 2.0).max(1.0)) {
                if let Some(bevel_grad) = LinearGradient::new(
                    Point::from_xy(cx, cy - r),
                    Point::from_xy(cx, cy + r),
                    MUELLE_LENS_BEVEL
                        .iter()
                        .map(|&(pos, c)| {
                            GradientStop::new(pos, Color::from_rgba8(c[0], c[1], c[2], c[3]))
                        })
                        .collect(),
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let mut paint = Paint::default();
                    paint.shader = bevel_grad;
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: 1.75,
                        ..Stroke::default()
                    };
                    pm.stroke_path(&bevel_circle, &paint, &stroke, Transform::identity(), None);
                }
            }
            if let Some(rim_circle) = circle_path(cx, cy, (r - 0.65).max(1.0)) {
                if let Some(rim_grad) = LinearGradient::new(
                    Point::from_xy(cx - r, cy - r),
                    Point::from_xy(cx + r, cy + r),
                    MUELLE_RIM_STOPS
                        .iter()
                        .map(|&(pos, a)| GradientStop::new(pos, Color::from_rgba8(255, 255, 255, a)))
                        .collect(),
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let mut paint = Paint::default();
                    paint.shader = rim_grad;
                    paint.anti_alias = true;
                    let stroke = Stroke {
                        width: 1.25,
                        ..Stroke::default()
                    };
                    pm.stroke_path(&rim_circle, &paint, &stroke, Transform::identity(), None);
                }
            }
            stroke_circle(&mut pm, cx, cy, r - 0.25, 0.8, [15, 23, 42, if input.hover { 50 } else { 32 }]);
        } else {
            // Crisp subtle white inner + slate outer hairline border
            stroke_circle(&mut pm, cx, cy, r - 1.1, 1.0, [255, 255, 255, 235]);
            stroke_circle(&mut pm, cx, cy, r - 0.3, 1.0, [15, 23, 42, if input.hover { 56 } else { 38 }]);
        }
    }

    // Subtle coral unread dot (top-right edge) for iPhone 11 notifications
    if input.unread_iphone > 0 {
        let dx = cx + r * 0.70;
        let dy = cy - r * 0.70;
        fill_circle(&mut pm, dx, dy, 6.0, [255, 255, 255, 245]);
        fill_circle(&mut pm, dx, dy, 4.5, [239, 68, 68, 255]);
    }

    // Subtle green dot (bottom-right edge) when Spotify is actively playing
    if input.media_playing {
        let dx = cx + r * 0.72;
        let dy = cy + r * 0.68;
        fill_circle(&mut pm, dx, dy, 5.0, [255, 255, 255, 245]);
        fill_circle(&mut pm, dx, dy, 3.6, [22, 163, 74, 255]);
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
