use crate::render::glass::{
    draw_arc, draw_glass_slab, draw_glass_slab_rim, draw_line, fill_circle, fill_rounded_rect,
    stroke_circle, stroke_rounded_rect, FontEngine, Hitbox,
};
use crate::render::icons::{draw_checkmark, draw_flame_icon};
use crate::render::widgets::{draw_widget_header, widget_window_size};
use crate::state::{current_week_key, AppState, WidgetKind};
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use std::f32::consts::PI;
use tiny_skia::Pixmap;

struct TaskDef {
    id: &'static str,
    label: &'static str,
    step_label: Option<&'static str>,
    done_text: &'static str,
}

const TASKS: [TaskDef; 6] = [
    TaskDef { id: "protein", label: "100g Protein", step_label: Some("+25g"), done_text: "Done" },
    TaskDef { id: "steps", label: "10k Steps", step_label: Some("+2k"), done_text: "Done" },
    TaskDef { id: "study", label: "Study Session", step_label: Some("+1h"), done_text: "Done" },
    TaskDef { id: "gym", label: "Gym", step_label: None, done_text: "Done" },
    TaskDef { id: "noporn", label: "No Porn", step_label: None, done_text: "Clean" },
    TaskDef { id: "sleep", label: "8 hrs Sleep", step_label: None, done_text: "Rested" },
];

#[allow(clippy::too_many_arguments)]
pub fn render_checklist(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    state: &AppState,
    reset_confirming: bool,
    is_popout: bool,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
    pointer: Option<(f32, f32)>,
    win_rel_x: f32,
    win_rel_y: f32,
) -> (Pixmap, Vec<Hitbox>) {
    let (ww, wh) = widget_window_size(WidgetKind::Checklist);
    let mut pm = Pixmap::new(ww as u32, wh as u32).unwrap();
    let mut hitboxes = Vec::new();

    let sx = HUB_GUTTER as f32;
    let sy = HUB_GUTTER as f32;
    let sw = (ww - HUB_GUTTER * 2) as f32;
    let sh = (wh - HUB_GUTTER * 2) as f32;

    draw_glass_slab(&mut pm, sx, sy, sw, sh, 26.0, wp, win_rel_x, win_rel_y, pointer);
    let content_y = draw_widget_header(
        &mut pm, fonts, &mut hitboxes, sx, sy, sw, "Checklist", is_popout, hover_id, pressed_id,
    );

    let cx = sx + 16.0;
    let cw = sw - 32.0;
    let cr = cx + cw;

    let today = state.today();
    let done_count = today.completed_count();
    let streak = state.compute_streak();
    let strip_y = content_y + 10.0;

    let streak_txt = format!("{}d", streak);
    let (stw, _) = fonts.measure_text(&streak_txt, 10.5, true, true);
    let pill_w = 22.0 + stw + 8.0;
    fill_rounded_rect(&mut pm, cx, strip_y - 10.0, pill_w, 20.0, 10.0, [255, 255, 255, 195]);
    stroke_rounded_rect(&mut pm, cx, strip_y - 10.0, pill_w, 20.0, 10.0, 1.0, [15, 23, 42, 26]);
    draw_flame_icon(&mut pm, cx + 11.0, strip_y);
    fonts.draw_text_opts(
        &mut pm, &streak_txt, cx + 21.0, strip_y, 10.5, true, true, [15, 23, 42, 238],
        false, false, true, false, false,
    );

    let status_txt = if done_count == 6 {
        "All daily goals complete".to_string()
    } else {
        let rem = 6 - done_count;
        format!("{} daily {} left", rem, if rem == 1 { "goal" } else { "goals" })
    };
    fonts.draw_text_opts(
        &mut pm,
        &status_txt,
        cx + pill_w + 10.0,
        strip_y,
        11.5,
        true,
        false,
        if done_count == 6 { [21, 128, 61, 250] } else { [71, 85, 105, 238] },
        false,
        false,
        true,
        false,
        false,
    );

    // Compact daily progress ring
    let ring_cx = cr - 14.0;
    let ring_cy = strip_y;
    let ring_r = 12.5;
    stroke_circle(&mut pm, ring_cx, ring_cy, ring_r, 2.2, [15, 23, 42, 26]);
    if done_count > 0 {
        draw_arc(
            &mut pm, ring_cx, ring_cy, ring_r, -PI * 0.5, 2.0 * PI * (done_count as f32 / 6.0),
            2.4, [22, 163, 74, 250],
        );
    }
    fonts.draw_text_opts(
        &mut pm, &format!("{done_count}/6"), ring_cx, ring_cy, 9.2, true, true,
        [15, 23, 42, 240], true, false, true, false, false,
    );

    let list_y = strip_y + 20.0;
    let row_h = 42.0;
    let row_gap = 6.0;

    for (i, t) in TASKS.iter().enumerate() {
        let ry = list_y + i as f32 * (row_h + row_gap);
        let (done, frac, readout) = match t.id {
            "protein" => (today.protein >= 100, (today.protein as f32 / 100.0).min(1.0), format!("{}/100g", today.protein)),
            "steps" => (today.steps >= 10, (today.steps as f32 / 10.0).min(1.0), format!("{}/10k", today.steps)),
            "study" => {
                let s = if (today.study - today.study.round()).abs() < 0.05 {
                    format!("{}/6h", today.study.round() as u32)
                } else {
                    format!("{:.1}/6h", today.study)
                };
                (today.study >= 5.99, (today.study / 6.0).min(1.0), s)
            }
            "gym" => (today.gym, if today.gym { 1.0 } else { 0.0 }, String::new()),
            "noporn" => (today.noporn, if today.noporn { 1.0 } else { 0.0 }, String::new()),
            _ => (today.sleep, if today.sleep { 1.0 } else { 0.0 }, String::new()),
        };

        let row_id = format!("task_row:{}", t.id);
        let row_hover = hover_id == Some(row_id.as_str());
        let bg = if done {
            [22, 163, 74, if row_hover { 38 } else { 26 }]
        } else {
            [255, 255, 255, if row_hover { 232 } else { 175 }]
        };
        let border = if done {
            [22, 163, 74, if row_hover { 96 } else { 68 }]
        } else {
            [15, 23, 42, if row_hover { 44 } else { 24 }]
        };
        fill_rounded_rect(&mut pm, cx, ry, cw, row_h, 13.0, bg);
        stroke_rounded_rect(&mut pm, cx, ry, cw, row_h, 13.0, 1.0, border);

        if t.step_label.is_some() && frac > 0.01 {
            fill_rounded_rect(
                &mut pm, cx + 6.0, ry + row_h - 3.0, (cw - 12.0) * frac, 2.2, 1.1, [22, 163, 74, 215],
            );
        }

        let cb_x = cx + 20.0;
        let cb_y = ry + row_h * 0.5;
        if done {
            fill_circle(&mut pm, cb_x, cb_y, 10.0, [22, 163, 74, 255]);
            draw_checkmark(&mut pm, cb_x, cb_y, 0.92, [255, 255, 255, 255]);
        } else {
            fill_circle(&mut pm, cb_x, cb_y, 10.0, [255, 255, 255, 210]);
            stroke_circle(&mut pm, cb_x, cb_y, 10.0, 1.4, [100, 116, 139, 135]);
        }

        fonts.draw_text_opts(
            &mut pm,
            t.label,
            cx + 39.0,
            cb_y,
            13.0,
            true,
            false,
            if done { [100, 116, 139, 200] } else { [15, 23, 42, 246] },
            false,
            false,
            true,
            false,
            done,
        );

        hitboxes.push(Hitbox::new(row_id, cx, ry, cw, row_h));

        if let Some(step_lbl) = t.step_label {
            let pill_w = 72.0;
            let pill_h = 25.0;
            let pill_x = cr - 9.0 - pill_w;
            let pill_y = ry + (row_h - pill_h) * 0.5;
            let minus_w = 24.0;
            let plus_w = pill_w - minus_w;
            let minus_id = format!("task_minus:{}", t.id);
            let plus_id = format!("task_plus:{}", t.id);

            fill_rounded_rect(&mut pm, pill_x, pill_y, pill_w, pill_h, 12.5, [255, 255, 255, 218]);
            stroke_rounded_rect(&mut pm, pill_x, pill_y, pill_w, pill_h, 12.5, 1.0, [15, 23, 42, 34]);

            if hover_id == Some(minus_id.as_str()) {
                fill_rounded_rect(&mut pm, pill_x + 1.0, pill_y + 1.0, minus_w - 1.0, pill_h - 2.0, 11.0, [15, 23, 42, 20]);
            }
            if hover_id == Some(plus_id.as_str()) {
                fill_rounded_rect(&mut pm, pill_x + minus_w, pill_y + 1.0, plus_w - 1.0, pill_h - 2.0, 11.0, [15, 23, 42, 24]);
            }
            draw_line(&mut pm, pill_x + minus_w, pill_y + 3.0, pill_x + minus_w, pill_y + pill_h - 3.0, 1.0, [15, 23, 42, 26]);

            fonts.draw_text_opts(
                &mut pm, "-", pill_x + minus_w * 0.5, pill_y + pill_h * 0.5, 13.0, true, false,
                [51, 65, 85, 235], true, false, true, false, false,
            );
            fonts.draw_text_opts(
                &mut pm, step_lbl, pill_x + minus_w + plus_w * 0.5, pill_y + pill_h * 0.5, 11.0, true, false,
                [15, 23, 42, 248], true, false, true, false, false,
            );

            hitboxes.push(Hitbox::new(minus_id, pill_x, pill_y, minus_w, pill_h));
            hitboxes.push(Hitbox::new(plus_id, pill_x + minus_w, pill_y, plus_w, pill_h));

            fonts.draw_text_opts(
                &mut pm,
                &readout,
                pill_x - 8.0,
                cb_y,
                11.0,
                true,
                true,
                if done { [21, 128, 61, 250] } else { [71, 85, 105, 235] },
                false,
                true,
                true,
                false,
                false,
            );
        } else {
            let tag = if done { t.done_text } else { "To do" };
            let tag_w = 54.0;
            let tag_h = 23.0;
            let tag_x = cr - 9.0 - tag_w;
            let tag_y = ry + (row_h - tag_h) * 0.5;
            fill_rounded_rect(
                &mut pm, tag_x, tag_y, tag_w, tag_h, 11.5,
                if done { [22, 163, 74, 34] } else { [15, 23, 42, 14] },
            );
            stroke_rounded_rect(
                &mut pm, tag_x, tag_y, tag_w, tag_h, 11.5, 1.0,
                if done { [22, 163, 74, 96] } else { [15, 23, 42, 24] },
            );
            fonts.draw_text_opts(
                &mut pm, tag, tag_x + tag_w * 0.5, tag_y + tag_h * 0.5, 11.0, true, false,
                if done { [21, 128, 61, 250] } else { [100, 116, 139, 225] },
                true, false, true, false, false,
            );
        }
    }

    // Weekly 10 km Run Capsule
    let wy = list_y + 6.0 * (row_h + row_gap) + 4.0;
    let wh_cap = 70.0;
    let km = state.weekly_km();
    let w_done = km >= 10;
    let w_hover = hover_id == Some("weekly_toggle");

    fill_rounded_rect(
        &mut pm, cx, wy, cw, wh_cap, 16.0,
        if w_done { [2, 132, 199, 28] } else { [255, 255, 255, if w_hover { 235 } else { 190 }] },
    );
    stroke_rounded_rect(
        &mut pm, cx, wy, cw, wh_cap, 16.0, 1.0,
        if w_done { [2, 132, 199, 105] } else { [15, 23, 42, 30] },
    );

    let wcb_x = cx + 21.0;
    let wcb_y = wy + 25.0;
    if w_done {
        fill_circle(&mut pm, wcb_x, wcb_y, 10.0, [2, 132, 199, 255]);
        draw_checkmark(&mut pm, wcb_x, wcb_y, 0.92, [255, 255, 255, 255]);
    } else {
        fill_circle(&mut pm, wcb_x, wcb_y, 10.0, [255, 255, 255, 225]);
        stroke_circle(&mut pm, wcb_x, wcb_y, 10.0, 1.4, [100, 116, 139, 135]);
    }

    fonts.draw_text_opts(
        &mut pm, "Weekly 10 km Run", cx + 40.0, wy + 18.0, 13.0, true, false,
        [15, 23, 42, 248], false, false, true, false, false,
    );
    let wk_sub = if w_done {
        format!("{km} / 10 km · Complete")
    } else {
        format!("{km} / 10 km · {}", current_week_key())
    };
    fonts.draw_text_opts(
        &mut pm, &wk_sub, cx + 40.0, wy + 34.0, 10.5, false, true,
        if w_done { [3, 105, 161, 250] } else { [71, 85, 105, 230] },
        false, false, true, false, false,
    );
    hitboxes.push(Hitbox::new("weekly_toggle", cx, wy, cw, wh_cap));

    let wp_w = 76.0;
    let wp_h = 25.0;
    let wp_x = cr - 10.0 - wp_w;
    let wp_y = wy + 13.0;
    fill_rounded_rect(&mut pm, wp_x, wp_y, wp_w, wp_h, 12.5, [255, 255, 255, 225]);
    stroke_rounded_rect(&mut pm, wp_x, wp_y, wp_w, wp_h, 12.5, 1.0, [15, 23, 42, 34]);
    draw_line(&mut pm, wp_x + 24.0, wp_y + 3.0, wp_x + 24.0, wp_y + wp_h - 3.0, 1.0, [15, 23, 42, 26]);
    fonts.draw_text_opts(
        &mut pm, "-", wp_x + 12.0, wp_y + wp_h * 0.5, 13.0, true, false,
        [51, 65, 85, if km > 0 { 235 } else { 95 }], true, false, true, false, false,
    );
    fonts.draw_text_opts(
        &mut pm, "+1 km", wp_x + 50.0, wp_y + wp_h * 0.5, 11.0, true, false,
        [15, 23, 42, 248], true, false, true, false, false,
    );
    hitboxes.push(Hitbox::new("weekly_minus", wp_x, wp_y, 24.0, wp_h));
    hitboxes.push(Hitbox::new("weekly_plus", wp_x + 24.0, wp_y, wp_w - 24.0, wp_h));

    let tx = cx + 12.0;
    let ty = wy + 52.0;
    let tw = cw - 24.0;
    fill_rounded_rect(&mut pm, tx, ty, tw, 7.5, 3.75, [15, 23, 42, 22]);
    if km > 0 {
        let fw = (tw * (km as f32 / 10.0).min(1.0)).max(8.0);
        fill_rounded_rect(&mut pm, tx, ty, fw, 7.5, 3.75, [2, 132, 199, 245]);
    }

    let fy = wy + wh_cap + 12.0;
    let rtxt = if reset_confirming { "Confirm reset?" } else { "Reset today" };
    let (rtw, _) = fonts.measure_text(rtxt, 11.0, false, false);
    let rbw = rtw + 18.0;
    let rbx = cr - rbw;
    let r_hover = hover_id == Some("reset_today");
    if reset_confirming {
        fill_rounded_rect(&mut pm, rbx, fy - 10.0, rbw, 21.0, 10.5, [239, 68, 68, 36]);
        stroke_rounded_rect(&mut pm, rbx, fy - 10.0, rbw, 21.0, 10.5, 1.0, [220, 38, 38, 120]);
    } else if r_hover {
        fill_rounded_rect(&mut pm, rbx, fy - 10.0, rbw, 21.0, 10.5, [15, 23, 42, 18]);
    }
    fonts.draw_text_opts(
        &mut pm,
        rtxt,
        rbx + rbw * 0.5,
        fy + 0.5,
        11.0,
        true,
        false,
        if reset_confirming { [185, 28, 28, 255] } else { [71, 85, 105, if r_hover { 248 } else { 205 }] },
        true,
        false,
        true,
        false,
        false,
    );
    hitboxes.push(Hitbox::new("reset_today", rbx, fy - 10.0, rbw, 21.0));

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, 26.0);
    (pm, hitboxes)
}
