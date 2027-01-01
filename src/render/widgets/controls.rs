use crate::render::glass::{
    draw_glass_slab, draw_glass_slab_rim, draw_line, fill_circle, fill_rounded_rect, stroke_circle,
    stroke_rounded_rect, FontEngine, Hitbox,
};
use crate::render::widgets::{draw_widget_header, widget_window_size};
use crate::services::controls::SystemSnapshot;
use crate::state::{GlassStyle, PinMode, WidgetKind};
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use tiny_skia::Pixmap;

/// Exact slider track X and width inside the Controls widget's local coordinate space.
pub fn controls_slider_track_x_w() -> (f32, f32) {
    let (ww, _) = widget_window_size(WidgetKind::Controls);
    let sx = HUB_GUTTER as f32;
    let sw = (ww - HUB_GUTTER * 2) as f32;
    let cx = sx + 16.0;
    let cw = sw - 32.0;
    (cx + 12.0, cw - 24.0)
}

#[allow(clippy::too_many_arguments)]
pub fn render_controls(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    sys: &SystemSnapshot,
    pin_mode: PinMode,
    locked: bool,
    glass_style: GlassStyle,
    is_popout: bool,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
    pointer: Option<(f32, f32)>,
    win_rel_x: f32,
    win_rel_y: f32,
) -> (Pixmap, Vec<Hitbox>) {
    let (ww, wh) = widget_window_size(WidgetKind::Controls);
    let mut pm = Pixmap::new(ww as u32, wh as u32).unwrap();
    let mut hitboxes = Vec::new();

    let sx = HUB_GUTTER as f32;
    let sy = HUB_GUTTER as f32;
    let sw = (ww - HUB_GUTTER * 2) as f32;
    let sh = (wh - HUB_GUTTER * 2) as f32;

    draw_glass_slab(&mut pm, sx, sy, sw, sh, 26.0, wp, win_rel_x, win_rel_y, pointer);
    let content_y = draw_widget_header(
        &mut pm, fonts, &mut hitboxes, sx, sy, sw, "Controls", is_popout, hover_id, pressed_id,
    );

    let cx = sx + 16.0;
    let cw = sw - 32.0;

    let vy = content_y + 4.0;
    fill_rounded_rect(&mut pm, cx, vy, cw, 68.0, 16.0, [255, 255, 255, 194]);
    stroke_rounded_rect(&mut pm, cx, vy, cw, 68.0, 16.0, 1.0, [15, 23, 42, 26]);

    let max_vol = sys.max_volume_pct.max(100);
    let vol_lbl = if sys.muted {
        format!("Muted ({}%)", sys.volume_pct)
    } else {
        format!("Volume · {}%", sys.volume_pct)
    };
    fonts.draw_text_opts(
        &mut pm,
        &vol_lbl,
        cx + 12.0,
        vy + 18.0,
        12.0,
        true,
        false,
        if sys.muted {
            [100, 116, 139, 235]
        } else if sys.volume_pct > 100 {
            [194, 65, 12, 248]
        } else {
            [15, 23, 42, 246]
        },
        false,
        false,
        true,
        false,
        false,
    );

    let mut bx = cx + cw - 10.0;
    for (id, lbl, w) in [
        ("ctrl_mute", if sys.muted { "Unmute" } else { "Mute" }, 54.0),
        ("ctrl_vol_up", "+", 28.0),
        ("ctrl_vol_down", "-", 28.0),
    ] {
        bx -= w;
        let hover = hover_id == Some(id);
        let pressed = pressed_id == Some(id);
        let active = id == "ctrl_mute" && sys.muted;
        fill_rounded_rect(
            &mut pm,
            bx,
            vy + 7.0,
            w,
            23.0,
            11.5,
            if active {
                [220, 38, 38, 235]
            } else if pressed {
                [15, 23, 42, 34]
            } else if hover {
                [15, 23, 42, 18]
            } else {
                [255, 255, 255, 224]
            },
        );
        stroke_rounded_rect(
            &mut pm,
            bx,
            vy + 7.0,
            w,
            23.0,
            11.5,
            1.0,
            [15, 23, 42, if active { 40 } else if hover { 52 } else { 32 }],
        );
        fonts.draw_text_opts(
            &mut pm,
            lbl,
            bx + w * 0.5,
            vy + 18.5,
            11.0,
            true,
            false,
            if active { [255, 255, 255, 255] } else { [15, 23, 42, 244] },
            true,
            false,
            true,
            false,
            false,
        );
        hitboxes.push(Hitbox::new(id, bx, vy + 7.0, w, 23.0));
        bx -= 6.0;
    }

    // Interactive precision volume slider track (click or drag anywhere for exact 1% control!)
    let (bar_x, bar_w) = controls_slider_track_x_w();
    let bar_h = 8.0;
    let bar_y = vy + 45.0;
    let bar_cy = bar_y + bar_h * 0.5;
    let slider_hover = hover_id == Some("ctrl_vol_slider");
    let slider_pressed = pressed_id == Some("ctrl_vol_slider");

    fill_rounded_rect(&mut pm, bar_x, bar_y, bar_w, bar_h, 4.0, [15, 23, 42, 24]);

    let vfrac = (sys.volume_pct as f32 / max_vol as f32).clamp(0.0, 1.0);
    let accent = if sys.muted {
        [148, 163, 184, 210]
    } else if sys.volume_pct > 100 {
        [234, 88, 12, 242]
    } else {
        [2, 132, 199, 245]
    };
    if vfrac > 0.005 {
        fill_rounded_rect(&mut pm, bar_x, bar_y, (bar_w * vfrac).max(8.0), bar_h, 4.0, accent);
    }

    // Subtle 100% reference tick when GNOME Over-Amplification (150%) is enabled
    if max_vol > 100 {
        let tick_x = bar_x + bar_w * (100.0 / max_vol as f32);
        draw_line(&mut pm, tick_x, bar_y - 2.0, tick_x, bar_y + bar_h + 2.0, 1.3, [15, 23, 42, 72]);
    }

    // Crisp tactile circular slider thumb knob
    let thumb_x = bar_x + bar_w * vfrac;
    let thumb_r = if slider_pressed {
        8.5
    } else if slider_hover {
        8.0
    } else {
        7.0
    };
    fill_circle(&mut pm, thumb_x, bar_cy + 1.0, thumb_r + 1.2, [15, 23, 42, 28]);
    fill_circle(&mut pm, thumb_x, bar_cy, thumb_r, [255, 255, 255, 255]);
    stroke_circle(&mut pm, thumb_x, bar_cy, thumb_r, 1.8, accent);

    // Generous hitbox for easy clicking & dragging along the track
    hitboxes.push(Hitbox::new(
        "ctrl_vol_slider",
        bar_x - 8.0,
        bar_y - 10.0,
        bar_w + 16.0,
        bar_h + 20.0,
    ));

    let grid_y = vy + 78.0;
    let gap = 10.0;
    let tile_w = (cw - gap) * 0.5;
    let tile_h = 52.0;

    let tiles = [
        ("ctrl_screenshot", "Screenshot", "Interactive", false),
        ("ctrl_lock_screen", "Lock Screen", "Session", false),
        (
            "pin_btn",
            if pin_mode == PinMode::Top { "Float on Top" } else { "Desktop Layer" },
            "Ball layer",
            pin_mode == PinMode::Top,
        ),
        (
            "lock_btn",
            if locked { "Locked" } else { "Unlocked" },
            "Ball drag",
            locked,
        ),
    ];

    for (i, (id, title, sub, active)) in tiles.iter().enumerate() {
        let col = i % 2;
        let row = i / 2;
        let tx = cx + col as f32 * (tile_w + gap);
        let ty = grid_y + row as f32 * (tile_h + gap);
        let hover = hover_id == Some(*id);
        fill_rounded_rect(
            &mut pm,
            tx,
            ty,
            tile_w,
            tile_h,
            15.0,
            if *active { [2, 132, 199, 28] } else { [255, 255, 255, if hover { 240 } else { 190 }] },
        );
        stroke_rounded_rect(
            &mut pm,
            tx,
            ty,
            tile_w,
            tile_h,
            15.0,
            1.0,
            if *active { [2, 132, 199, 125] } else { [15, 23, 42, if hover { 46 } else { 26 }] },
        );
        fonts.draw_text_opts(
            &mut pm,
            title,
            tx + 12.0,
            ty + 19.0,
            12.5,
            true,
            false,
            if *active { [3, 105, 161, 255] } else { [15, 23, 42, 246] },
            false,
            false,
            true,
            false,
            false,
        );
        fonts.draw_text_opts(
            &mut pm,
            sub,
            tx + 12.0,
            ty + 36.0,
            10.5,
            false,
            false,
            [71, 85, 105, 220],
            false,
            false,
            true,
            false,
            false,
        );
        hitboxes.push(Hitbox::new(*id, tx, ty, tile_w, tile_h));
    }

    // Optional Appearance / Muelle Glass selector card
    let style_y = grid_y + 2.0 * (tile_h + gap);
    let style_h = 52.0;
    fill_rounded_rect(&mut pm, cx, style_y, cw, style_h, 15.0, [255, 255, 255, 190]);
    stroke_rounded_rect(&mut pm, cx, style_y, cw, style_h, 15.0, 1.0, [15, 23, 42, 26]);
    fonts.draw_text_opts(
        &mut pm,
        "Glass Effect",
        cx + 12.0,
        style_y + 15.0,
        10.5,
        true,
        false,
        [71, 85, 105, 224],
        false,
        false,
        true,
        false,
        false,
    );

    let seg_y = style_y + 24.0;
    let seg_h = 22.0;
    let seg_gap = 6.0;
    let seg_w = (cw - 24.0 - seg_gap) * 0.5;
    for (idx, (id, lbl, target_style)) in [
        ("glass_style_frosted", "Frosted White", GlassStyle::Frosted),
        ("glass_style_muelle", "Muelle Glass", GlassStyle::MuelleGlass),
    ]
    .iter()
    .enumerate()
    {
        let sx_seg = cx + 12.0 + idx as f32 * (seg_w + seg_gap);
        let active = glass_style == *target_style;
        let hover = hover_id == Some(*id);
        let pressed = pressed_id == Some(*id);
        fill_rounded_rect(
            &mut pm,
            sx_seg,
            seg_y,
            seg_w,
            seg_h,
            11.0,
            if active {
                [2, 132, 199, 238]
            } else if pressed {
                [15, 23, 42, 34]
            } else if hover {
                [15, 23, 42, 18]
            } else {
                [255, 255, 255, 224]
            },
        );
        stroke_rounded_rect(
            &mut pm,
            sx_seg,
            seg_y,
            seg_w,
            seg_h,
            11.0,
            1.0,
            if active {
                [2, 132, 199, 255]
            } else {
                [15, 23, 42, if hover { 46 } else { 28 }]
            },
        );
        fonts.draw_text_opts(
            &mut pm,
            lbl,
            sx_seg + seg_w * 0.5,
            seg_y + seg_h * 0.5,
            10.5,
            true,
            false,
            if active {
                [255, 255, 255, 255]
            } else {
                [15, 23, 42, 238]
            },
            true,
            false,
            true,
            false,
            false,
        );
        hitboxes.push(Hitbox::new(*id, sx_seg, seg_y, seg_w, seg_h));
    }

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, 26.0);
    (pm, hitboxes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_controls_renders_interactive_volume_slider_hitbox() {
        let fonts = FontEngine::new();
        let wp = WallpaperCache::empty(1920, 1080);
        let sys = SystemSnapshot {
            volume_pct: 83,
            muted: false,
            max_volume_pct: 150,
            ..Default::default()
        };
        let (_, hits) = render_controls(
            &fonts,
            &wp,
            &sys,
            PinMode::Top,
            false,
            GlassStyle::Frosted,
            false,
            None,
            None,
            None,
            0.0,
            0.0,
        );
        let slider = hits
            .iter()
            .find(|h| h.id == "ctrl_vol_slider")
            .expect("interactive volume slider hitbox missing");
        assert!(slider.w > 200.0 && slider.h >= 24.0);
        assert!(hits.iter().any(|h| h.id == "glass_style_frosted"));
        assert!(hits.iter().any(|h| h.id == "glass_style_muelle"));
    }
}
