use crate::render::glass::{
    draw_glass_slab_rim, fill_rounded_rect, glass_style, rounded_rect_path, MUELLE_LENS_COATING,
};
use crate::state::GlassStyle;
use crate::wallpaper::WallpaperCache;
#[cfg(target_os = "linux")]
use std::process::Command;
use std::time::{Duration, Instant};
use tiny_skia::{FillRule, Mask, Pixmap, Transform};

pub const FRAME_INTERVAL: Duration = Duration::from_micros(16_667); // 60.0 FPS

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

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

/// Smooth quintic ease-out: crisp launch, buttery slow settle with zero harsh snap.
#[inline]
pub fn ease_out_expo_soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        let u = 1.0 - t;
        1.0 - u * u * u * u * u
    }
}

/// Critically-tuned organic spring with gentle ~1.5% settle for opening transitions.
#[inline]
pub fn ease_spring_open(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let decay = (-7.6 * t).exp();
    let osc = (t * 5.8).cos() + 0.12 * (t * 5.8).sin();
    let raw = 1.0 - decay * osc;
    let end = 1.0 - (-7.6f32).exp() * ((5.8f32).cos() + 0.12 * (5.8f32).sin());
    (raw / end).clamp(0.0, 1.02)
}

/// Compute the next fixed-cadence 60fps frame deadline without drift.
pub fn advance_frame_deadline(prev: Instant, now: Instant) -> Instant {
    let next = prev + FRAME_INTERVAL;
    if next > now {
        next
    } else {
        now + Duration::from_millis(2)
    }
}

pub fn gnome_animations_enabled() -> bool {
    #[cfg(target_os = "linux")]
    {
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
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::BOOL;
        use windows::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
        };
        let mut enabled = BOOL(1);
        let _ = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(&mut enabled as *mut BOOL as *mut _),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        enabled.as_bool()
    }
}

/// Sample a piecewise-linear RGBA gradient at normalized `t in [0, 1]`.
fn sample_stops(stops: &[(f32, [u8; 4])], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    for w in stops.windows(2) {
        let (p0, c0) = w[0];
        let (p1, c1) = w[1];
        if t <= p1 {
            let f = if (p1 - p0).abs() < 1e-5 {
                0.0
            } else {
                ((t - p0) / (p1 - p0)).clamp(0.0, 1.0)
            };
            return [
                (c0[0] as f32 + (c1[0] as f32 - c0[0] as f32) * f).round() as u8,
                (c0[1] as f32 + (c1[1] as f32 - c0[1] as f32) * f).round() as u8,
                (c0[2] as f32 + (c1[2] as f32 - c0[2] as f32) * f).round() as u8,
                (c0[3] as f32 + (c1[3] as f32 - c0[3] as f32) * f).round() as u8,
            ];
        }
    }
    stops.last().map(|s| s.1).unwrap_or([0, 0, 0, 0])
}

#[inline]
fn over_rgb(dst: [u8; 3], src: [u8; 4]) -> [u8; 3] {
    let sa = src[3] as u32;
    let inv = 255 - sa;
    [
        ((src[0] as u32 * sa + dst[0] as u32 * inv + 127) / 255).min(255) as u8,
        ((src[1] as u32 * sa + dst[1] as u32 * inv + 127) / 255).min(255) as u8,
        ((src[2] as u32 * sa + dst[2] as u32 * inv + 127) / 255).min(255) as u8,
    ]
}

/// Pre-bake the active theme's blurred wallpaper backdrop across the stage ONCE per transition.
fn prebake_stage_backdrop(
    wp: &WallpaperCache,
    stage_w: u32,
    stage_h: u32,
    stage_rel_x: f32,
    stage_rel_y: f32,
    grad_top_y: f32,
    grad_h: f32,
) -> Vec<u8> {
    let w = stage_w as usize;
    let h = stage_h as usize;
    let mut out = vec![0u8; w * h * 4];
    let inv_h = 1.0 / grad_h.max(1.0);
    let is_muelle = glass_style() == GlassStyle::MuelleGlass;

    for py in 0..h {
        let fy = py as f32;
        let gy = ((fy - grad_top_y) * inv_h).clamp(0.0, 1.0);
        let row_off = py * w * 4;

        if is_muelle {
            let coat = sample_stops(&MUELLE_LENS_COATING, gy);
            let sheen_a = if gy < 0.15 {
                ((1.0 - gy / 0.15) * 68.0).round() as u8
            } else {
                0
            };
            for px in 0..w {
                let rgb = wp
                    .sample_core(stage_rel_x + px as f32, stage_rel_y + fy)
                    .unwrap_or([236, 240, 246]);
                let c1 = over_rgb(rgb, [246, 250, 255, 128]);
                let c2 = over_rgb(c1, coat);
                let c3 = if sheen_a > 0 {
                    over_rgb(c2, [255, 255, 255, sheen_a])
                } else {
                    c2
                };
                let idx = row_off + px * 4;
                out[idx] = c3[0];
                out[idx + 1] = c3[1];
                out[idx + 2] = c3[2];
                out[idx + 3] = 255;
            }
        } else {
            let gr = 255.0 - 9.0 * gy;
            let gg = 255.0 - 6.0 * gy;
            let gb = 255.0 - 2.0 * gy;
            let ga = (214.0 - 8.0 * gy).round() as u32;
            let inv_a = 255 - ga;
            let g_r = (gr as u32 * ga + 127) / 255;
            let g_g = (gg as u32 * ga + 127) / 255;
            let g_b = (gb as u32 * ga + 127) / 255;

            for px in 0..w {
                let rgb = wp
                    .sample_core(stage_rel_x + px as f32, stage_rel_y + fy)
                    .unwrap_or([236, 240, 246]);
                let r = (g_r + (rgb[0] as u32 * inv_a + 127) / 255).min(255) as u8;
                let g = (g_g + (rgb[1] as u32 * inv_a + 127) / 255).min(255) as u8;
                let b = (g_b + (rgb[2] as u32 * inv_a + 127) / 255).min(255) as u8;
                let idx = row_off + px * 4;
                out[idx] = r;
                out[idx + 1] = g;
                out[idx + 2] = b;
                out[idx + 3] = 255;
            }
        }
    }
    out
}

/// Fast 2-layer soft neutral shadow during motion (half the rasterizer cost of 4-layer static shadow).
fn draw_anim_shadow(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32) {
    for (spread, dy, alpha) in [(9.0, 4.5, 16u8), (4.0, 2.0, 26u8)] {
        fill_rounded_rect(
            pixmap,
            x - spread,
            y - spread * 0.55 + dy,
            w + spread * 2.0,
            h + spread * 2.0,
            r + spread * 0.85,
            [15, 23, 42, alpha],
        );
    }
}

pub struct TransitionAnim {
    pub kind: TransitionKind,
    /// Pure foreground UI of source state (transparent background, zero shell/shadow).
    pub from_content: Pixmap,
    /// Pure foreground UI of target state (transparent background, zero shell/shadow).
    pub to_content: Pixmap,
    /// Full resting snapshot of target hub canvas (returned on completion).
    pub to_pm: Pixmap,
    /// Visual slab/orb rect inside the fixed hub canvas at t=0.
    pub from_rect: AnimRect,
    /// Visual slab/orb rect inside the fixed hub canvas at t=1.
    pub to_rect: AnimRect,
    /// Offset of `from_content` origin inside the fixed hub canvas.
    pub from_pm_offset: (f32, f32),
    /// Offset of `to_content` origin inside the fixed hub canvas.
    pub to_pm_offset: (f32, f32),
    pub stage_w: u32,
    pub stage_h: u32,
    pub started_at: Instant,
    pub next_frame_at: Instant,
    pub awaiting_vsync_serial: Option<u32>,
    pub last_present_at: Instant,
    pub duration: Duration,
    stage_backdrop: Vec<u8>,
    frame_buf: Pixmap,
    mask_buf: Mask,
}

impl TransitionAnim {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kind: TransitionKind,
        from_content: Pixmap,
        to_content: Pixmap,
        to_pm: Pixmap,
        from_rect: AnimRect,
        to_rect: AnimRect,
        from_pm_offset: (f32, f32),
        to_pm_offset: (f32, f32),
        stage_w: u32,
        stage_h: u32,
        duration: Duration,
        wp: &WallpaperCache,
        stage_rel_x: f32,
        stage_rel_y: f32,
    ) -> Self {
        let sw = stage_w.max(1);
        let sh = stage_h.max(1);
        let stage_backdrop = prebake_stage_backdrop(
            wp,
            sw,
            sh,
            stage_rel_x,
            stage_rel_y,
            to_rect.y,
            to_rect.h,
        );
        let now = Instant::now();
        Self {
            kind,
            from_content,
            to_content,
            to_pm,
            from_rect,
            to_rect,
            from_pm_offset,
            to_pm_offset,
            stage_w: sw,
            stage_h: sh,
            started_at: now,
            next_frame_at: now,
            awaiting_vsync_serial: None,
            last_present_at: now,
            duration,
            stage_backdrop,
            frame_buf: Pixmap::new(sw, sh).unwrap(),
            mask_buf: Mask::new(sw, sh).unwrap(),
        }
    }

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

    /// Render one zero-allocation 60fps interpolated frame into `self.frame_buf` (~2-3ms).
    /// Returns `true` when the transition has reached completion (`t >= 1.0`).
    pub fn render_into_buffer(&mut self, now: Instant) -> bool {
        let raw_t = self.progress(now);
        if raw_t >= 1.0 {
            return true;
        }

        let eased_geom = match self.kind {
            TransitionKind::ExpandFromBall => ease_spring_open(raw_t),
            _ => ease_out_expo_soft(raw_t),
        };
        let eased_slide = ease_out_expo_soft(raw_t);
        let cur = AnimRect::lerp(self.from_rect, self.to_rect, eased_geom);

        // Zero-allocation clear
        self.frame_buf.data_mut().fill(0);
        self.mask_buf.data_mut().fill(0);

        // 1. Clean 2-layer soft shadow under the morphing card
        draw_anim_shadow(&mut self.frame_buf, cur.x, cur.y, cur.w, cur.h, cur.r);

        // 2. Single frosted white blurred shell from pre-baked stage backdrop
        if let Some(path) = rounded_rect_path(cur.x, cur.y, cur.w, cur.h, cur.r) {
            self.mask_buf
                .fill_path(&path, FillRule::Winding, true, Transform::identity());
            blit_masked_backdrop(
                &mut self.frame_buf,
                &self.stage_backdrop,
                &self.mask_buf,
                cur.x,
                cur.y,
                cur.w,
                cur.h,
            );

            // 3. Composite pure foreground UI inside the morphing mask (zero double-opacity!)
            let fade_in = |start: f32| -> f32 {
                let u = ((raw_t - start) / (1.0 - start)).clamp(0.0, 1.0);
                1.0 - (1.0 - u) * (1.0 - u)
            };
            let fade_out = |end: f32| -> f32 {
                let u = (raw_t / end).clamp(0.0, 1.0);
                (1.0 - u) * (1.0 - u)
            };
            // Pure 1:1 translation on SlideForward/SlideBack keeps text razor-sharp and ~4x faster!
            let (from_alpha, to_alpha, from_dx, to_dx, from_scale, to_scale) = match self.kind {
                TransitionKind::ExpandFromBall => (
                    fade_out(0.36),
                    fade_in(0.10),
                    0.0,
                    0.0,
                    1.0 + 0.22 * eased_slide,
                    0.88 + 0.12 * eased_geom,
                ),
                TransitionKind::CollapseToBall => (
                    fade_out(0.55),
                    fade_in(0.30),
                    0.0,
                    0.0,
                    1.0 - 0.14 * eased_slide,
                    1.14 - 0.14 * eased_slide,
                ),
                TransitionKind::SlideForward => (
                    fade_out(0.48),
                    fade_in(0.10),
                    -24.0 * eased_slide,
                    24.0 * (1.0 - eased_slide),
                    1.0,
                    1.0,
                ),
                TransitionKind::SlideBack => (
                    fade_out(0.48),
                    fade_in(0.10),
                    24.0 * eased_slide,
                    -24.0 * (1.0 - eased_slide),
                    1.0,
                    1.0,
                ),
            };

            let (fcx, fcy) = self.from_rect.center();
            let (tcx, tcy) = self.to_rect.center();
            let (ccx, ccy) = cur.center();

            if from_alpha > 0.015 {
                let (pivot_x, pivot_y, dest_x, dest_y) = match self.kind {
                    TransitionKind::ExpandFromBall => (fcx, fcy, fcx, fcy),
                    TransitionKind::CollapseToBall => (fcx, fcy, ccx, ccy),
                    _ => (fcx, fcy, fcx + from_dx, fcy),
                };
                composite_transformed(
                    &mut self.frame_buf,
                    &self.from_content,
                    &self.mask_buf,
                    self.from_pm_offset,
                    (pivot_x, pivot_y),
                    (dest_x, dest_y),
                    from_scale,
                    from_alpha,
                    cur,
                );
            }

            if to_alpha > 0.015 {
                let (pivot_x, pivot_y, dest_x, dest_y) = match self.kind {
                    TransitionKind::ExpandFromBall => (tcx, tcy, ccx, ccy),
                    TransitionKind::CollapseToBall => (tcx, tcy, tcx, tcy),
                    _ => (tcx, tcy, tcx + to_dx, tcy),
                };
                composite_transformed(
                    &mut self.frame_buf,
                    &self.to_content,
                    &self.mask_buf,
                    self.to_pm_offset,
                    (pivot_x, pivot_y),
                    (dest_x, dest_y),
                    to_scale,
                    to_alpha,
                    cur,
                );
            }
        }

        // 4. Crisp outer hairline rim on top of the morphing slab
        draw_glass_slab_rim(&mut self.frame_buf, cur.x, cur.y, cur.w, cur.h, cur.r);
        false
    }

    pub fn current_frame(&self) -> &Pixmap {
        &self.frame_buf
    }

    pub fn into_target_pm(self) -> Pixmap {
        self.to_pm
    }
}

/// Paint pre-baked frosted white backdrop pixels through the rounded-rect mask over the shadow.
fn blit_masked_backdrop(
    dst: &mut Pixmap,
    backdrop: &[u8],
    mask: &Mask,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    let pw = dst.width() as usize;
    let ph = dst.height() as usize;
    let x0 = (x.floor() as isize).max(0) as usize;
    let y0 = (y.floor() as isize).max(0) as usize;
    let x1 = ((x + w).ceil() as usize).min(pw);
    let y1 = ((y + h).ceil() as usize).min(ph);
    let mdata = mask.data();
    let ddata = dst.data_mut();

    for py in y0..y1 {
        let row = py * pw;
        for px in x0..x1 {
            let ma = mdata[row + px] as u32;
            if ma == 0 {
                continue;
            }
            let idx = (row + px) * 4;
            if ma == 255 {
                ddata[idx] = backdrop[idx];
                ddata[idx + 1] = backdrop[idx + 1];
                ddata[idx + 2] = backdrop[idx + 2];
                ddata[idx + 3] = 255;
            } else {
                let inv = 255 - ma;
                let sr = (backdrop[idx] as u32 * ma + 127) / 255;
                let sg = (backdrop[idx + 1] as u32 * ma + 127) / 255;
                let sb = (backdrop[idx + 2] as u32 * ma + 127) / 255;
                ddata[idx] = (sr + (ddata[idx] as u32 * inv + 127) / 255).min(255) as u8;
                ddata[idx + 1] = (sg + (ddata[idx + 1] as u32 * inv + 127) / 255).min(255) as u8;
                ddata[idx + 2] = (sb + (ddata[idx + 2] as u32 * inv + 127) / 255).min(255) as u8;
                ddata[idx + 3] = (ma + (ddata[idx + 3] as u32 * inv + 127) / 255).min(255) as u8;
            }
        }
    }
}

/// Fast scaled + translated premultiplied composite of pure foreground UI clipped to `mask`.
#[allow(clippy::too_many_arguments)]
fn composite_transformed(
    dst: &mut Pixmap,
    src: &Pixmap,
    mask: &Mask,
    src_stage_off: (f32, f32),
    src_pivot: (f32, f32),
    dst_pivot: (f32, f32),
    scale: f32,
    alpha: f32,
    clip_rect: AnimRect,
) {
    let a_scale = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    if a_scale == 0 || scale <= 0.05 {
        return;
    }

    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let sw = src.width() as i32;
    let sh = src.height() as i32;
    let sdata = src.data();
    let mdata = mask.data();
    let ddata = dst.data_mut();

    let clip_y0 = (clip_rect.y.floor() as i32).max(0);
    let clip_y1 = ((clip_rect.y + clip_rect.h).ceil() as i32).min(dh);
    let clip_x0 = (clip_rect.x.floor() as i32).max(0);
    let clip_x1 = ((clip_rect.x + clip_rect.w).ceil() as i32).min(dw);

    // Fast 1:1 integer translation path (sharp text + SIMD-friendly loop)
    if (scale - 1.0).abs() < 0.002 {
        let ox = (src_stage_off.0 + (dst_pivot.0 - src_pivot.0)).round() as i32;
        let oy = (src_stage_off.1 + (dst_pivot.1 - src_pivot.1)).round() as i32;
        let cy0 = clip_y0.max(oy);
        let cy1 = clip_y1.min(oy + sh);
        let cx0 = clip_x0.max(ox);
        let cx1 = clip_x1.min(ox + sw);

        for dy in cy0..cy1 {
            let sy = dy - oy;
            let d_row = (dy * dw) as usize;
            let s_row = (sy * sw) as usize;
            for dx in cx0..cx1 {
                let si = (s_row + (dx - ox) as usize) * 4;
                let sa_raw = sdata[si + 3] as u32;
                if sa_raw == 0 {
                    continue;
                }
                let ma = mdata[d_row + dx as usize] as u32;
                if ma == 0 {
                    continue;
                }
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
        return;
    }

    // Tight destination bounding box of the scaled source intersected with clip_rect
    let dst_left = dst_pivot.0 + (src_stage_off.0 - src_pivot.0) * scale;
    let dst_top = dst_pivot.1 + (src_stage_off.1 - src_pivot.1) * scale;
    let dst_right = dst_left + sw as f32 * scale;
    let dst_bottom = dst_top + sh as f32 * scale;

    let x0 = clip_x0.max(dst_left.floor() as i32);
    let x1 = clip_x1.min(dst_right.ceil() as i32);
    let y0 = clip_y0.max(dst_top.floor() as i32);
    let y1 = clip_y1.min(dst_bottom.ceil() as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let inv_s = 1.0 / scale;
    let step_x = (inv_s * 65536.0) as i64;
    let step_y = step_x;
    let start_sx_f = (x0 as f32 - dst_pivot.0) * inv_s + src_pivot.0 - src_stage_off.0;
    let start_sy_f = (y0 as f32 - dst_pivot.1) * inv_s + src_pivot.1 - src_stage_off.1;
    let start_sx_fp = (start_sx_f * 65536.0) as i64;
    let mut sy_fp = (start_sy_f * 65536.0) as i64;
    let max_sx = sw - 2;
    let max_sy = sh - 2;

    for dy in y0..y1 {
        let sy0 = (sy_fp >> 16) as i32;
        if sy0 >= 0 && sy0 <= max_sy {
            let fy = ((sy_fp >> 8) & 0xFF) as u32;
            let ify = 256 - fy;
            let s_row0 = (sy0 * sw) as usize;
            let s_row1 = s_row0 + sw as usize;
            let d_row = (dy * dw) as usize;
            let mut sx_fp = start_sx_fp;

            for dx in x0..x1 {
                let sx0 = (sx_fp >> 16) as i32;
                if sx0 >= 0 && sx0 <= max_sx {
                    let i00 = (s_row0 + sx0 as usize) * 4;
                    let i10 = i00 + 4;
                    let i01 = (s_row1 + sx0 as usize) * 4;
                    let i11 = i01 + 4;
                    if (sdata[i00 + 3] | sdata[i10 + 3] | sdata[i01 + 3] | sdata[i11 + 3]) != 0 {
                        let ma = mdata[d_row + dx as usize] as u32;
                        if ma != 0 {
                            let fx = ((sx_fp >> 8) & 0xFF) as u32;
                            let ifx = 256 - fx;
                            let w00 = (ifx * ify) >> 8;
                            let w10 = (fx * ify) >> 8;
                            let w01 = (ifx * fy) >> 8;
                            let w11 = (fx * fy) >> 8;

                            let sa_raw = (sdata[i00 + 3] as u32 * w00
                                + sdata[i10 + 3] as u32 * w10
                                + sdata[i01 + 3] as u32 * w01
                                + sdata[i11 + 3] as u32 * w11)
                                >> 8;
                            if sa_raw != 0 {
                                let k = (a_scale * ma + 32512) / 65025;
                                if k != 0 {
                                    let r0 = (sdata[i00] as u32 * w00
                                        + sdata[i10] as u32 * w10
                                        + sdata[i01] as u32 * w01
                                        + sdata[i11] as u32 * w11)
                                        >> 8;
                                    let g0 = (sdata[i00 + 1] as u32 * w00
                                        + sdata[i10 + 1] as u32 * w10
                                        + sdata[i01 + 1] as u32 * w01
                                        + sdata[i11 + 1] as u32 * w11)
                                        >> 8;
                                    let b0 = (sdata[i00 + 2] as u32 * w00
                                        + sdata[i10 + 2] as u32 * w10
                                        + sdata[i01 + 2] as u32 * w01
                                        + sdata[i11 + 2] as u32 * w11)
                                        >> 8;

                                    let sr = (r0 * k + 127) / 255;
                                    let sg = (g0 * k + 127) / 255;
                                    let sb = (b0 * k + 127) / 255;
                                    let sa = (sa_raw * k + 127) / 255;
                                    let inv = 255 - sa;
                                    let di = (d_row + dx as usize) * 4;
                                    ddata[di] =
                                        (sr + (ddata[di] as u32 * inv + 127) / 255).min(255) as u8;
                                    ddata[di + 1] =
                                        (sg + (ddata[di + 1] as u32 * inv + 127) / 255).min(255)
                                            as u8;
                                    ddata[di + 2] =
                                        (sb + (ddata[di + 2] as u32 * inv + 127) / 255).min(255)
                                            as u8;
                                    ddata[di + 3] =
                                        (sa + (ddata[di + 3] as u32 * inv + 127) / 255).min(255)
                                            as u8;
                                }
                            }
                        }
                    }
                }
                sx_fp += step_x;
            }
        }
        sy_fp += step_y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::glass::{render_without_shell, FontEngine};
    use crate::render::menu::{render_menu, MenuRenderInput};
    use crate::state::PinMode;

    #[test]
    fn test_easing_boundaries_and_smoothness() {
        assert_eq!(ease_out_expo_soft(0.0), 0.0);
        assert_eq!(ease_out_expo_soft(1.0), 1.0);
        assert!(ease_out_expo_soft(0.5) > 0.85);
        assert_eq!(ease_spring_open(0.0), 0.0);
        assert_eq!(ease_spring_open(1.0), 1.0);
        assert!(ease_spring_open(0.5) > 0.85);
    }

    #[test]
    fn test_frame_deadline_pacer_maintains_60fps_cadence() {
        let t0 = Instant::now();
        let next = advance_frame_deadline(t0, t0 + Duration::from_millis(4));
        assert_eq!(next.duration_since(t0), FRAME_INTERVAL);

        let late = advance_frame_deadline(t0, t0 + Duration::from_millis(40));
        assert!(late > t0 + Duration::from_millis(40));
        assert!(late <= t0 + Duration::from_millis(45));
    }

    #[test]
    fn test_render_without_shell_leaves_slab_background_transparent() {
        let fonts = FontEngine::new();
        let wp = WallpaperCache::empty(1920, 1080);
        let input = MenuRenderInput {
            daily_done: 3,
            daily_total: 6,
            unread_iphone: 0,
            iphone_connected: false,
            media_playing: false,
            focus_running: false,
            locked: false,
            pin_mode: PinMode::Top,
            hover_id: None,
            pressed_id: None,
            pointer: None,
            win_rel_x: 0.0,
            win_rel_y: 0.0,
        };
        let (content_pm, _) = render_without_shell(|| render_menu(&fonts, &wp, &input));
        assert_eq!(content_pm.pixel(25, 25).unwrap().alpha(), 0);
        let lit = content_pm.data().chunks_exact(4).filter(|p| p[3] > 100).count();
        assert!(lit > 500, "expected foreground UI pixels, got {lit}");
    }

    #[test]
    fn test_transition_anim_renders_smoothly_with_reused_buffers() {
        let wp = WallpaperCache::empty(1920, 1080);
        let mut anim = TransitionAnim::new(
            TransitionKind::ExpandFromBall,
            Pixmap::new(92, 92).unwrap(),
            Pixmap::new(320, 332).unwrap(),
            Pixmap::new(404, 538).unwrap(),
            AnimRect { x: 320.0, y: 20.0, w: 64.0, h: 64.0, r: 32.0 },
            AnimRect { x: 104.0, y: 20.0, w: 280.0, h: 292.0, r: 28.0 },
            (306.0, 6.0),
            (84.0, 0.0),
            404,
            538,
            Duration::from_millis(260),
            &wp,
            100.0,
            40.0,
        );
        let t0 = anim.started_at;
        let done_mid = anim.render_into_buffer(t0 + Duration::from_millis(120));
        assert!(!done_mid);
        assert_eq!((anim.current_frame().width(), anim.current_frame().height()), (404, 538));
        assert!(anim.current_frame().pixel(250, 160).unwrap().alpha() > 200);

        let done_end = anim.render_into_buffer(t0 + Duration::from_millis(300));
        assert!(done_end);
    }
}
