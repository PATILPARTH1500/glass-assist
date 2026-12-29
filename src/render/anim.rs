use crate::render::glass::{draw_glass_slab, draw_glass_slab_rim, rounded_rect_path};
use crate::wallpaper::WallpaperCache;
use std::process::Command;
use std::time::{Duration, Instant};
use tiny_skia::{FillRule, Mask, Pixmap, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransitionKind {
    ExpandFromBall,
    CollapseToBall,
    SlideForward,
    SlideBack,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnimRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl AnimRect {
    pub fn lerp(a: Self, b: Self, t: f32) -> Self {
        Self {
            x: a.x + (b.x - a.x) * t,
            y: a.y + (b.y - a.y) * t,
            w: (a.w + (b.w - a.w) * t).max(20.0),
            h: (a.h + (b.h - a.h) * t).max(20.0),
            r: (a.r + (b.r - a.r) * t).max(4.0),
        }
    }
}

/// Smooth Apple-style spring-out curve: fast crisp launch, soft zero-jank settle.
#[inline]
pub fn ease_out_expo_soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        1.0 - (1.0 - t).powi(4)
    }
}

/// Gentle spring overshoot (~1.8% organic bounce) for opening transitions.
#[inline]
pub fn ease_spring_open(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    // Underdamped critically-tuned spring normalized so f(0)=0, f(1)=1
    let decay = (-7.2 * t).exp();
    let osc = (t * 6.2).cos() + 0.14 * (t * 6.2).sin();
    let raw = 1.0 - decay * osc;
    let end = 1.0 - (-7.2f32).exp() * ((6.2f32).cos() + 0.14 * (6.2f32).sin());
    (raw / end).clamp(0.0, 1.03)
}

pub fn gnome_animations_enabled() -> bool {
    let Ok(out) = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
    else {
        return true;
    };
    if !out.status.success() {
        return true;
    }
    String::from_utf8_lossy(&out.stdout).trim() != "false"
}

pub struct TransitionAnim {
    pub kind: TransitionKind,
    pub from_pm: Pixmap,
    pub to_pm: Pixmap,
    /// Visual slab/orb rect inside the `stage` coordinate space at t=0.
    pub from_rect: AnimRect,
    /// Visual slab/orb rect inside the `stage` coordinate space at t=1.
    pub to_rect: AnimRect,
    /// Offset of `from_pm` origin inside the `stage` coordinate space.
    pub from_pm_offset: (f32, f32),
    /// Offset of `to_pm` origin inside the `stage` coordinate space.
    pub to_pm_offset: (f32, f32),
    pub stage_w: u32,
    pub stage_h: u32,
    pub stage_win_x: i32,
    pub stage_win_y: i32,
    pub target_win_x: i32,
    pub target_win_y: i32,
    pub target_win_w: u16,
    pub target_win_h: u16,
    pub started_at: Instant,
    pub duration: Duration,
}

impl TransitionAnim {
    pub fn progress(&self, now: Instant) -> f32 {
        let dur = self.duration.as_secs_f32();
        if dur <= 0.001 {
            return 1.0;
        }
        (now.saturating_duration_since(self.started_at).as_secs_f32() / dur).clamp(0.0, 1.0)
    }

    pub fn current_rect(&self, now: Instant) -> AnimRect {
        let raw_t = self.progress(now);
        let eased = match self.kind {
            TransitionKind::ExpandFromBall => ease_spring_open(raw_t),
            _ => ease_out_expo_soft(raw_t),
        };
        AnimRect::lerp(self.from_rect, self.to_rect, eased)
    }

    /// Render one 60fps interpolated frame on the fixed transparent stage.
    /// Returns `(frame_pixmap, finished)`.
    pub fn render_frame(
        &self,
        now: Instant,
        wp: &WallpaperCache,
        stage_rel_x: f32,
        stage_rel_y: f32,
    ) -> (Pixmap, bool) {
        let raw_t = self.progress(now);
        if raw_t >= 1.0 {
            return (self.to_pm.clone(), true);
        }

        let eased_geom = match self.kind {
            TransitionKind::ExpandFromBall => ease_spring_open(raw_t),
            _ => ease_out_expo_soft(raw_t),
        };
        let eased_slide = ease_out_expo_soft(raw_t);
        let cur = AnimRect::lerp(self.from_rect, self.to_rect, eased_geom);

        let mut pm = Pixmap::new(self.stage_w.max(1), self.stage_h.max(1)).unwrap();

        // 1. Paint smoothly morphing frosted white blur shell
        draw_glass_slab(
            &mut pm,
            cur.x,
            cur.y,
            cur.w,
            cur.h,
            cur.r,
            wp,
            stage_rel_x,
            stage_rel_y,
            None,
        );

        // 2. Clip inner content strictly inside the morphing rounded card
        if let Some(path) = rounded_rect_path(
            cur.x + 1.0,
            cur.y + 1.0,
            (cur.w - 2.0).max(2.0),
            (cur.h - 2.0).max(2.0),
            (cur.r - 1.0).max(1.0),
        ) {
            if let Some(mut mask) = Mask::new(pm.width(), pm.height()) {
                mask.fill_path(&path, FillRule::Winding, true, Transform::identity());

                let (from_alpha, to_alpha, from_dx, to_dx) = match self.kind {
                    TransitionKind::ExpandFromBall => (
                        (1.0 - raw_t * 2.4).clamp(0.0, 1.0),
                        ((raw_t - 0.14) / 0.86).clamp(0.0, 1.0),
                        0.0,
                        0.0,
                    ),
                    TransitionKind::CollapseToBall => (
                        (1.0 - raw_t * 1.9).clamp(0.0, 1.0),
                        ((raw_t - 0.25) / 0.75).clamp(0.0, 1.0),
                        0.0,
                        0.0,
                    ),
                    TransitionKind::SlideForward => (
                        (1.0 - raw_t * 1.9).clamp(0.0, 1.0),
                        ((raw_t - 0.12) / 0.88).clamp(0.0, 1.0),
                        -22.0 * eased_slide,
                        24.0 * (1.0 - eased_slide),
                    ),
                    TransitionKind::SlideBack => (
                        (1.0 - raw_t * 1.9).clamp(0.0, 1.0),
                        ((raw_t - 0.12) / 0.88).clamp(0.0, 1.0),
                        22.0 * eased_slide,
                        -24.0 * (1.0 - eased_slide),
                    ),
                };

                if from_alpha > 0.02 {
                    composite_interior(
                        &mut pm,
                        &self.from_pm,
                        &mask,
                        self.from_pm_offset.0 + from_dx,
                        self.from_pm_offset.1,
                        from_alpha,
                    );
                }
                if to_alpha > 0.02 {
                    composite_interior(
                        &mut pm,
                        &self.to_pm,
                        &mask,
                        self.to_pm_offset.0 + to_dx,
                        self.to_pm_offset.1,
                        to_alpha,
                    );
                }
            }
        }

        // 3. Crisp outer hairline border on top of morphing frame
        draw_glass_slab_rim(&mut pm, cur.x, cur.y, cur.w, cur.h, cur.r);
        (pm, false)
    }
}

/// Fast premultiplied alpha composite of `src` into `dst` clipped by `mask` with global `alpha`.
fn composite_interior(
    dst: &mut Pixmap,
    src: &Pixmap,
    mask: &Mask,
    off_x: f32,
    off_y: f32,
    alpha: f32,
) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let sw = src.width() as i32;
    let sh = src.height() as i32;
    let ox = off_x.round() as i32;
    let oy = off_y.round() as i32;
    let a_scale = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    if a_scale == 0 {
        return;
    }

    let sdata = src.data();
    let mdata = mask.data();
    let ddata = dst.data_mut();

    let y0 = oy.max(0);
    let y1 = (oy + sh).min(dh);
    let x0 = ox.max(0);
    let x1 = (ox + sw).min(dw);

    for dy in y0..y1 {
        let sy = dy - oy;
        let d_row = (dy * dw) as usize;
        let s_row = (sy * sw) as usize;
        for dx in x0..x1 {
            let ma = mdata[d_row + dx as usize] as u32;
            if ma == 0 {
                continue;
            }
            let si = (s_row + (dx - ox) as usize) * 4;
            let sa_raw = sdata[si + 3] as u32;
            if sa_raw == 0 {
                continue;
            }
            // Effective opacity factor = (a_scale * ma) / 65025
            let k = (a_scale * ma + 32512) / 65025;
            if k == 0 {
                continue;
            }
            let sr = (sdata[si] as u32 * k + 127) / 255;
            let sg = (sdata[si + 1] as u32 * k + 127) / 255;
            let sb = (sdata[si + 2] as u32 * k + 127) / 255;
            let sa = (sa_raw * k + 127) / 255;
            let inv = 255 - sa;

            let di = (d_row + dx as usize) * 4;
            ddata[di] = (sr + (ddata[di] as u32 * inv + 127) / 255).min(255) as u8;
            ddata[di + 1] = (sg + (ddata[di + 1] as u32 * inv + 127) / 255).min(255) as u8;
            ddata[di + 2] = (sb + (ddata[di + 2] as u32 * inv + 127) / 255).min(255) as u8;
            ddata[di + 3] = (sa + (ddata[di + 3] as u32 * inv + 127) / 255).min(255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_easing_boundaries_and_smoothness() {
        assert_eq!(ease_out_expo_soft(0.0), 0.0);
        assert_eq!(ease_out_expo_soft(1.0), 1.0);
        assert!(ease_out_expo_soft(0.5) > 0.8);
        assert_eq!(ease_spring_open(0.0), 0.0);
        assert_eq!(ease_spring_open(1.0), 1.0);
        assert!(ease_spring_open(0.5) > 0.85);
    }

    #[test]
    fn test_morph_rect_interpolates_ball_to_menu_and_back() {
        let ball = AnimRect { x: 236.0, y: 20.0, w: 64.0, h: 64.0, r: 32.0 };
        let menu = AnimRect { x: 20.0, y: 20.0, w: 280.0, h: 292.0, r: 28.0 };
        let mid = AnimRect::lerp(ball, menu, 0.5);
        assert!((mid.w - 172.0).abs() < 0.01);
        assert!((mid.h - 178.0).abs() < 0.01);
        assert!((mid.r - 30.0).abs() < 0.01);
    }

    #[test]
    fn test_transition_render_frame_completes_cleanly_at_end() {
        let wp = WallpaperCache::empty(1920, 1080);
        let t0 = Instant::now();
        let anim = TransitionAnim {
            kind: TransitionKind::SlideForward,
            from_pm: Pixmap::new(320, 332).unwrap(),
            to_pm: Pixmap::new(404, 538).unwrap(),
            from_rect: AnimRect { x: 104.0, y: 20.0, w: 280.0, h: 292.0, r: 28.0 },
            to_rect: AnimRect { x: 20.0, y: 20.0, w: 364.0, h: 498.0, r: 26.0 },
            from_pm_offset: (84.0, 0.0),
            to_pm_offset: (0.0, 0.0),
            stage_w: 404,
            stage_h: 538,
            stage_win_x: 100,
            stage_win_y: 40,
            target_win_x: 100,
            target_win_y: 40,
            target_win_w: 404,
            target_win_h: 538,
            started_at: t0,
            duration: Duration::from_millis(220),
        };
        let (mid_pm, done_mid) = anim.render_frame(t0 + Duration::from_millis(100), &wp, 100.0, 40.0);
        assert!(!done_mid);
        assert_eq!((mid_pm.width(), mid_pm.height()), (404, 538));
        assert!(mid_pm.pixel(200, 120).unwrap().alpha() > 150);

        let (end_pm, done_end) = anim.render_frame(t0 + Duration::from_millis(250), &wp, 100.0, 40.0);
        assert!(done_end);
        assert_eq!((end_pm.width(), end_pm.height()), (404, 538));
    }
}
