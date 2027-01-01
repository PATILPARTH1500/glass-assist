use crate::render::glass::{
    draw_arc, draw_glass_slab, draw_glass_slab_rim, draw_line, fill_circle, fill_rounded_rect,
    stroke_circle, stroke_rounded_rect, FontEngine, Hitbox,
};
use crate::render::icons::{draw_checkmark, draw_close_icon, draw_flame_icon};
use crate::render::widgets::{draw_widget_header, widget_window_size};
use crate::state::{current_week_key, AppState, WidgetKind};
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use std::f32::consts::PI;
use tiny_skia::Pixmap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChecklistEditField {
    AddNew,
    Rename(String),
}

#[derive(Debug, Clone, Default)]
pub struct ChecklistEditState {
    pub editing: bool,
    pub active_field: Option<ChecklistEditField>,
    pub draft: String,
}

impl ChecklistEditState {
    pub fn is_typing(&self) -> bool {
        self.editing && self.active_field.is_some()
    }

    pub fn close(&mut self) {
        self.editing = false;
        self.active_field = None;
        self.draft.clear();
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_checklist(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    state: &AppState,
    edit: &ChecklistEditState,
    scroll_idx: usize,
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
    let total = state.daily_total();
    let done_count = state.day_completed_count(&today);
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

    let status_txt = if edit.editing {
        "Edit tasks (tap to rename)".to_string()
    } else if total == 0 {
        "Tap Edit to add tasks".to_string()
    } else if done_count == total {
        "All daily goals complete".to_string()
    } else {
        let rem = total - done_count;
        format!("{} {} left", rem, if rem == 1 { "goal" } else { "goals" })
    };
    fonts.draw_text_opts(
        &mut pm,
        &status_txt,
        cx + pill_w + 8.0,
        strip_y,
        11.2,
        true,
        false,
        if edit.editing {
            [2, 132, 199, 250]
        } else if total > 0 && done_count == total {
            [21, 128, 61, 250]
        } else {
            [71, 85, 105, 238]
        },
        false,
        false,
        true,
        false,
        false,
    );

    // Compact daily progress ring (far right)
    let ring_cx = cr - 14.0;
    let ring_cy = strip_y;
    let ring_r = 12.5;
    stroke_circle(&mut pm, ring_cx, ring_cy, ring_r, 2.2, [15, 23, 42, 26]);
    if total > 0 && done_count > 0 {
        draw_arc(
            &mut pm,
            ring_cx,
            ring_cy,
            ring_r,
            -PI * 0.5,
            2.0 * PI * (done_count as f32 / total as f32),
            2.4,
            [22, 163, 74, 250],
        );
    }
    fonts.draw_text_opts(
        &mut pm,
        &format!("{done_count}/{total}"),
        ring_cx,
        ring_cy,
        8.8,
        true,
        true,
        [15, 23, 42, 240],
        true,
        false,
        true,
        false,
        false,
    );

    // Edit / Done toggle button just left of the progress ring
    let edit_lbl = if edit.editing { "Done" } else { "Edit" };
    let edit_w = 42.0;
    let edit_h = 20.0;
    let edit_x = ring_cx - ring_r - 8.0 - edit_w;
    let edit_y = strip_y - edit_h * 0.5;
    let edit_hover = hover_id == Some("checklist_edit_toggle");
    fill_rounded_rect(
        &mut pm,
        edit_x,
        edit_y,
        edit_w,
        edit_h,
        10.0,
        if edit.editing {
            [2, 132, 199, if edit_hover { 255 } else { 235 }]
        } else {
            [255, 255, 255, if edit_hover { 244 } else { 190 }]
        },
    );
    stroke_rounded_rect(
        &mut pm,
        edit_x,
        edit_y,
        edit_w,
        edit_h,
        10.0,
        1.0,
        if edit.editing { [2, 132, 199, 120] } else { [15, 23, 42, 32] },
    );
    fonts.draw_text_opts(
        &mut pm,
        edit_lbl,
        edit_x + edit_w * 0.5,
        edit_y + edit_h * 0.5,
        10.5,
        true,
        false,
        if edit.editing { [255, 255, 255, 255] } else { [15, 23, 42, 238] },
        true,
        false,
        true,
        false,
        false,
    );
    hitboxes.push(Hitbox::new("checklist_edit_toggle", edit_x, edit_y, edit_w, edit_h));

    let list_y = strip_y + 20.0;
    let row_h = 42.0;
    let row_gap = 6.0;
    let max_visible = 6usize;
    let max_scroll = state.tasks.len().saturating_sub(max_visible);
    let start = scroll_idx.min(max_scroll);

    if state.tasks.is_empty() {
        fill_rounded_rect(&mut pm, cx, list_y + 12.0, cw, 64.0, 14.0, [255, 255, 255, 185]);
        stroke_rounded_rect(&mut pm, cx, list_y + 12.0, cw, 64.0, 14.0, 1.0, [15, 23, 42, 24]);
        fonts.draw_text_opts(
            &mut pm,
            "No tasks yet — add one below!",
            cx + cw * 0.5,
            list_y + 44.0,
            12.0,
            true,
            false,
            [71, 85, 105, 230],
            true,
            false,
            true,
            false,
            false,
        );
    }

    for (slot, t) in state.tasks.iter().skip(start).take(max_visible).enumerate() {
        let ry = list_y + slot as f32 * (row_h + row_gap);
        let (done, frac, readout) = state.task_progress(&today, t);

        if edit.editing {
            let is_renaming = edit.active_field == Some(ChecklistEditField::Rename(t.id.clone()));
            let rename_id = format!("task_rename:{}", t.id);
            let del_id = format!("task_delete:{}", t.id);
            let row_hover = hover_id == Some(rename_id.as_str());

            fill_rounded_rect(
                &mut pm,
                cx,
                ry,
                cw,
                row_h,
                13.0,
                if is_renaming {
                    [255, 255, 255, 250]
                } else {
                    [255, 255, 255, if row_hover { 236 } else { 192 }]
                },
            );
            stroke_rounded_rect(
                &mut pm,
                cx,
                ry,
                cw,
                row_h,
                13.0,
                if is_renaming { 1.6 } else { 1.0 },
                if is_renaming { [2, 132, 199, 235] } else { [15, 23, 42, 30] },
            );

            let display = if is_renaming {
                format!("{}|", edit.draft)
            } else {
                t.label.clone()
            };
            let trunc = fonts.truncate_text(&display, cw - 54.0, 12.8, true, false);
            fonts.draw_text_opts(
                &mut pm,
                &trunc,
                cx + 14.0,
                ry + row_h * 0.5,
                12.8,
                true,
                false,
                if is_renaming { [2, 132, 199, 255] } else { [15, 23, 42, 244] },
                false,
                false,
                true,
                false,
                false,
            );
            hitboxes.push(Hitbox::new(rename_id, cx, ry, cw - 36.0, row_h));

            // Crisp delete button on right
            let dx = cr - 20.0;
            let dy = ry + row_h * 0.5;
            let dhover = hover_id == Some(del_id.as_str());
            fill_circle(&mut pm, dx, dy, 11.0, [239, 68, 68, if dhover { 46 } else { 22 }]);
            draw_close_icon(&mut pm, dx, dy, [220, 38, 38, 242]);
            hitboxes.push(Hitbox::new(del_id, dx - 12.0, dy - 12.0, 24.0, 24.0));
            continue;
        }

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

        let label_max_w = if t.step_label.is_some() { cw - 175.0 } else { cw - 110.0 };
        let label_trunc = fonts.truncate_text(&t.label, label_max_w, 13.0, true, false);
        fonts.draw_text_opts(
            &mut pm,
            &label_trunc,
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

        if let Some(ref step_lbl) = t.step_label {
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
            let tag = if done { t.done_text.as_str() } else { "To do" };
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

    let wy = list_y + 6.0 * (row_h + row_gap) + 4.0;
    let wh_cap = 70.0;

    if edit.editing {
        // Inline "+ Add new task" capsule in Edit mode
        let adding = edit.active_field == Some(ChecklistEditField::AddNew);
        fill_rounded_rect(
            &mut pm,
            cx,
            wy,
            cw,
            wh_cap,
            16.0,
            if adding { [255, 255, 255, 245] } else { [255, 255, 255, 200] },
        );
        stroke_rounded_rect(
            &mut pm,
            cx,
            wy,
            cw,
            wh_cap,
            16.0,
            if adding { 1.5 } else { 1.0 },
            if adding { [2, 132, 199, 225] } else { [15, 23, 42, 32] },
        );

        let add_btn_w = 56.0;
        let add_btn_h = 30.0;
        let add_btn_x = cr - 10.0 - add_btn_w;
        let add_btn_y = wy + 12.0;
        let add_hover = hover_id == Some("task_add_submit");
        fill_rounded_rect(
            &mut pm,
            add_btn_x,
            add_btn_y,
            add_btn_w,
            add_btn_h,
            15.0,
            [2, 132, 199, if add_hover { 255 } else { 235 }],
        );
        fonts.draw_text_opts(
            &mut pm,
            "Add",
            add_btn_x + add_btn_w * 0.5,
            add_btn_y + add_btn_h * 0.5,
            12.0,
            true,
            false,
            [255, 255, 255, 255],
            true,
            false,
            true,
            false,
            false,
        );

        let input_txt = if adding {
            format!("{}|", edit.draft)
        } else {
            "+ Add new task...".into()
        };
        let trunc_in = fonts.truncate_text(&input_txt, cw - add_btn_w - 30.0, 12.5, adding, false);
        fonts.draw_text_opts(
            &mut pm,
            &trunc_in,
            cx + 14.0,
            wy + 27.0,
            12.5,
            adding,
            false,
            if adding { [15, 23, 42, 248] } else { [100, 116, 139, 220] },
            false,
            false,
            true,
            false,
            false,
        );

        fonts.draw_text_opts(
            &mut pm,
            "Press Enter to save · Esc to cancel",
            cx + 14.0,
            wy + 54.0,
            10.0,
            false,
            false,
            [100, 116, 139, 215],
            false,
            false,
            true,
            false,
            false,
        );

        hitboxes.push(Hitbox::new("task_add_box", cx, wy, cw - add_btn_w - 14.0, wh_cap));
        hitboxes.push(Hitbox::new("task_add_submit", add_btn_x, add_btn_y, add_btn_w, add_btn_h));

        // Footer in edit mode: Restore defaults
        let fy = wy + wh_cap + 12.0;
        let def_w = 104.0;
        let def_hover = hover_id == Some("tasks_reset_defaults");
        if def_hover {
            fill_rounded_rect(&mut pm, cx, fy - 10.0, def_w, 21.0, 10.5, [15, 23, 42, 18]);
        }
        fonts.draw_text_opts(
            &mut pm,
            "Restore defaults",
            cx + def_w * 0.5,
            fy + 0.5,
            10.8,
            true,
            false,
            [71, 85, 105, if def_hover { 248 } else { 205 }],
            true,
            false,
            true,
            false,
            false,
        );
        hitboxes.push(Hitbox::new("tasks_reset_defaults", cx, fy - 10.0, def_w, 21.0));
    } else {
        // Weekly 10 km Run Capsule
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
        if state.tasks.len() > max_visible {
            fonts.draw_text_opts(
                &mut pm,
                &format!("Scroll ({}/{})", start + 1, state.tasks.len()),
                cx + 2.0,
                fy + 0.5,
                10.0,
                false,
                true,
                [100, 116, 139, 215],
                false,
                false,
                true,
                false,
                false,
            );
        }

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
    }

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, 26.0);
    (pm, hitboxes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_checklist_edit_mode_exposes_add_rename_and_delete_hitboxes() {
        let fonts = FontEngine::new();
        let wp = WallpaperCache::empty(1920, 1080);
        let st = AppState::default();
        let edit = ChecklistEditState {
            editing: true,
            active_field: Some(ChecklistEditField::AddNew),
            draft: "Meditate 10m".into(),
        };
        let (_, hits) = render_checklist(
            &fonts, &wp, &st, &edit, 0, false, false, None, None, None, 0.0, 0.0,
        );
        assert!(hits.iter().any(|h| h.id == "checklist_edit_toggle"));
        assert!(hits.iter().any(|h| h.id == "task_add_box"));
        assert!(hits.iter().any(|h| h.id == "task_add_submit"));
        assert!(hits.iter().any(|h| h.id == "task_rename:protein"));
        assert!(hits.iter().any(|h| h.id == "task_delete:protein"));
        assert!(hits.iter().any(|h| h.id == "tasks_reset_defaults"));
    }
}
