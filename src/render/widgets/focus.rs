use crate::render::glass::{
    draw_arc, draw_glass_slab, draw_glass_slab_rim, fill_circle, fill_rounded_rect, stroke_circle,
    stroke_rounded_rect, FontEngine, Hitbox,
};
use crate::render::widgets::{draw_widget_header, widget_window_size};
use crate::state::{FocusTimerState, WidgetKind};
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use std::f32::consts::PI;
use tiny_skia::Pixmap;

#[allow(clippy::too_many_arguments)]
pub fn render_focus(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    timer: &FocusTimerState,
    today_study_hrs: f32,
    is_popout: bool,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
    pointer: Option<(f32, f32)>,
    win_rel_x: f32,
    win_rel_y: f32,
) -> (Pixmap, Vec<Hitbox>) {
    let (ww, wh) = widget_window_size(WidgetKind::Focus);
    let mut pm = Pixmap::new(ww as u32, wh as u32).unwrap();
    let mut hitboxes = Vec::new();

    let sx = HUB_GUTTER as f32;
    let sy = HUB_GUTTER as f32;
    let sw = (ww - HUB_GUTTER * 2) as f32;
    let sh = (wh - HUB_GUTTER * 2) as f32;

    draw_glass_slab(&mut pm, sx, sy, sw, sh, 26.0, wp, win_rel_x, win_rel_y, pointer);
    let content_y = draw_widget_header(
        &mut pm, fonts, &mut hitboxes, sx, sy, sw, "Focus", is_popout, hover_id, pressed_id,
    );

    let mid_x = sx + sw * 0.5;
    let ring_cy = content_y + 72.0;
    let ring_r = 58.0;

    fill_circle(&mut pm, mid_x, ring_cy, ring_r, [255, 255, 255, 195]);
    stroke_circle(&mut pm, mid_x, ring_cy, ring_r, 4.5, [15, 23, 42, 24]);
    let frac = timer.progress_fraction();
    if frac > 0.002 {
        draw_arc(
            &mut pm, mid_x, ring_cy, ring_r, -PI * 0.5, 2.0 * PI * frac, 4.8,
            if timer.running { [2, 132, 199, 250] } else { [22, 163, 74, 245] },
        );
    }

    let mins = timer.remaining_secs / 60;
    let secs = timer.remaining_secs % 60;
    fonts.draw_text_opts(
        &mut pm, &format!("{mins:02}:{secs:02}"), mid_x, ring_cy - 4.0, 24.0, true, true,
        [15, 23, 42, 250], true, false, true, false, false,
    );
    fonts.draw_text_opts(
        &mut pm, &format!("Study {:.1}/6h", today_study_hrs), mid_x, ring_cy + 19.0, 10.5, false, true,
        [71, 85, 105, 225], true, false, true, false, false,
    );

    let py = ring_cy + ring_r + 22.0;
    let presets = [25u32, 50, 60];
    let pw_pill = 64.0;
    let pgap = 10.0;
    let total_pw = pw_pill * 3.0 + pgap * 2.0;
    let start_px = mid_x - total_pw * 0.5;
    for (i, m) in presets.iter().enumerate() {
        let bx = start_px + i as f32 * (pw_pill + pgap);
        let id = format!("focus_preset:{m}");
        let active = timer.preset_mins == *m;
        let hover = hover_id == Some(id.as_str());
        fill_rounded_rect(
            &mut pm, bx, py, pw_pill, 26.0, 13.0,
            if active { [2, 132, 199, 240] } else { [255, 255, 255, if hover { 240 } else { 188 }] },
        );
        stroke_rounded_rect(
            &mut pm, bx, py, pw_pill, 26.0, 13.0, 1.0,
            if active { [2, 132, 199, 255] } else { [15, 23, 42, 28] },
        );
        fonts.draw_text_opts(
            &mut pm, &format!("{m}m"), bx + pw_pill * 0.5, py + 13.0, 11.5, true, true,
            if active { [255, 255, 255, 255] } else { [15, 23, 42, 232] },
            true, false, true, false, false,
        );
        hitboxes.push(Hitbox::new(id, bx, py, pw_pill, 26.0));
    }

    let by = py + 40.0;
    let start_w = 132.0;
    let reset_w = 78.0;
    let bx1 = mid_x - (start_w + reset_w + 10.0) * 0.5;
    let bx2 = bx1 + start_w + 10.0;

    let shover = hover_id == Some("focus_toggle");
    fill_rounded_rect(
        &mut pm, bx1, by, start_w, 34.0, 17.0,
        if timer.running {
            [217, 119, 6, if shover { 255 } else { 235 }]
        } else {
            [22, 163, 74, if shover { 255 } else { 235 }]
        },
    );
    fonts.draw_text_opts(
        &mut pm, if timer.running { "Pause" } else { "Start" }, bx1 + start_w * 0.5, by + 17.0,
        13.0, true, false, [255, 255, 255, 255], true, false, true, false, false,
    );
    hitboxes.push(Hitbox::new("focus_toggle", bx1, by, start_w, 34.0));

    let rhover = hover_id == Some("focus_reset");
    fill_rounded_rect(&mut pm, bx2, by, reset_w, 34.0, 17.0, [255, 255, 255, if rhover { 242 } else { 195 }]);
    stroke_rounded_rect(&mut pm, bx2, by, reset_w, 34.0, 17.0, 1.0, [15, 23, 42, 32]);
    fonts.draw_text_opts(
        &mut pm, "Reset", bx2 + reset_w * 0.5, by + 17.0, 12.5, true, false,
        [15, 23, 42, 236], true, false, true, false, false,
    );
    hitboxes.push(Hitbox::new("focus_reset", bx2, by, reset_w, 34.0));

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, 26.0);
    (pm, hitboxes)
}
