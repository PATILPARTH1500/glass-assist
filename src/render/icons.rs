use crate::render::glass::{
    draw_arc, draw_line, fill_circle, fill_rounded_rect, stroke_circle, stroke_rounded_rect,
};
use std::f32::consts::PI;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

pub fn draw_checkmark(pm: &mut Pixmap, cx: f32, cy: f32, scale: f32, color: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 4.4 * scale, cy + 0.3 * scale);
    pb.line_to(cx - 1.2 * scale, cy + 3.4 * scale);
    pb.line_to(cx + 4.8 * scale, cy - 3.3 * scale);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 2.1 * scale,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn draw_back_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx + 2.2, cy - 4.5);
    pb.line_to(cx - 2.4, cy);
    pb.line_to(cx + 2.2, cy + 4.5);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 1.8,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn draw_popout_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    stroke_rounded_rect(pm, cx - 5.0, cy - 3.0, 8.0, 8.0, 1.8, 1.35, color);
    draw_line(pm, cx - 0.5, cy + 0.5, cx + 5.0, cy - 5.0, 1.5, color);
    draw_line(pm, cx + 1.5, cy - 5.0, cx + 5.0, cy - 5.0, 1.5, color);
    draw_line(pm, cx + 5.0, cy - 5.0, cx + 5.0, cy - 1.5, 1.5, color);
}

pub fn draw_close_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    draw_line(pm, cx - 3.8, cy - 3.8, cx + 3.8, cy + 3.8, 1.65, color);
    draw_line(pm, cx + 3.8, cy - 3.8, cx - 3.8, cy + 3.8, 1.65, color);
}

pub fn draw_collapse_ball_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    stroke_circle(pm, cx, cy, 4.9, 1.45, color);
    draw_line(pm, cx - 2.3, cy, cx + 2.3, cy, 1.45, color);
}

pub fn draw_pin_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    draw_line(pm, cx - 3.2, cy - 4.6, cx + 3.2, cy - 4.6, 1.45, color);
    draw_line(pm, cx - 2.0, cy - 4.6, cx - 2.0, cy - 0.8, 1.45, color);
    draw_line(pm, cx + 2.0, cy - 4.6, cx + 2.0, cy - 0.8, 1.45, color);
    draw_line(pm, cx - 4.0, cy + 1.2, cx + 4.0, cy + 1.2, 1.45, color);
    draw_line(pm, cx - 2.0, cy - 0.8, cx - 4.0, cy + 1.2, 1.45, color);
    draw_line(pm, cx + 2.0, cy - 0.8, cx + 4.0, cy + 1.2, 1.45, color);
    draw_line(pm, cx, cy + 1.2, cx, cy + 5.2, 1.45, color);
}

pub fn draw_lock_icon(pm: &mut Pixmap, cx: f32, cy: f32, locked: bool, color: [u8; 4]) {
    stroke_rounded_rect(pm, cx - 4.2, cy - 0.4, 8.4, 6.0, 1.6, 1.45, color);
    if locked {
        draw_arc(pm, cx, cy - 0.6, 2.7, PI, PI, 1.45, color);
    } else {
        draw_arc(pm, cx, cy - 1.1, 2.7, PI, PI * 0.72, 1.45, color);
    }
}

pub fn draw_flame_icon(pm: &mut Pixmap, cx: f32, cy: f32) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - 5.2);
    pb.cubic_to(cx + 3.2, cy - 2.0, cx + 4.2, cy + 0.8, cx + 2.8, cy + 3.6);
    pb.cubic_to(cx + 1.6, cy + 5.4, cx - 1.6, cy + 5.4, cx - 2.8, cy + 3.6);
    pb.cubic_to(cx - 4.2, cy + 1.2, cx - 2.6, cy - 1.8, cx, cy - 5.2);
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(251, 191, 36, 248);
        paint.anti_alias = true;
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

// ---- AssistiveTouch Tile Icons (24x24 optical space centered at cx, cy) ----

pub fn draw_tile_checklist(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    stroke_rounded_rect(pm, cx - 9.0, cy - 9.0, 18.0, 18.0, 4.5, 1.6, color);
    draw_checkmark(pm, cx, cy + 0.2, 1.05, [22, 163, 74, 255]);
}

pub fn draw_tile_spotify(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    stroke_circle(pm, cx, cy, 9.5, 1.6, color);
    draw_arc(pm, cx, cy + 4.0, 8.2, -PI * 0.72, PI * 0.44, 1.8, [22, 163, 74, 255]);
    draw_arc(pm, cx, cy + 6.0, 7.2, -PI * 0.69, PI * 0.38, 1.6, [22, 163, 74, 235]);
    draw_arc(pm, cx, cy + 8.0, 6.2, -PI * 0.65, PI * 0.30, 1.4, [22, 163, 74, 215]);
}

pub fn draw_tile_iphone(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    stroke_rounded_rect(pm, cx - 6.2, cy - 10.0, 12.4, 20.0, 3.0, 1.6, color);
    draw_line(pm, cx - 2.2, cy - 7.3, cx + 2.2, cy - 7.3, 1.4, color);
    draw_line(pm, cx - 2.2, cy + 7.6, cx + 2.2, cy + 7.6, 1.4, color);
}

pub fn draw_tile_focus(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    stroke_circle(pm, cx, cy + 1.0, 8.2, 1.6, color);
    draw_line(pm, cx - 2.5, cy - 9.2, cx + 2.5, cy - 9.2, 1.6, color);
    draw_line(pm, cx, cy + 1.0, cx, cy - 3.6, 1.6, [2, 132, 199, 255]);
    draw_line(pm, cx, cy + 1.0, cx + 3.4, cy + 2.6, 1.6, [2, 132, 199, 255]);
}

pub fn draw_tile_controls(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    draw_line(pm, cx - 8.5, cy - 4.0, cx + 8.5, cy - 4.0, 1.6, color);
    fill_circle(pm, cx - 3.0, cy - 4.0, 2.7, [15, 23, 42, 235]);
    draw_line(pm, cx - 8.5, cy + 4.0, cx + 8.5, cy + 4.0, 1.6, color);
    fill_circle(pm, cx + 3.2, cy + 4.0, 2.7, [2, 132, 199, 255]);
}

pub fn draw_tile_system(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 9.5, cy + 0.5);
    pb.line_to(cx - 4.8, cy + 0.5);
    pb.line_to(cx - 2.2, cy - 6.5);
    pb.line_to(cx + 1.8, cy + 6.5);
    pb.line_to(cx + 4.6, cy - 1.5);
    pb.line_to(cx + 9.5, cy - 1.5);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: 1.75,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn draw_play_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 4.2, cy - 6.0);
    pb.line_to(cx + 6.2, cy);
    pb.line_to(cx - 4.2, cy + 6.0);
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        paint.anti_alias = true;
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub fn draw_pause_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    fill_rounded_rect(pm, cx - 5.2, cy - 6.0, 3.4, 12.0, 1.2, color);
    fill_rounded_rect(pm, cx + 1.8, cy - 6.0, 3.4, 12.0, 1.2, color);
}

pub fn draw_prev_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    // Crisp filled rounded bar + optically balanced left-pointing triangle
    fill_rounded_rect(pm, cx - 6.2, cy - 5.8, 2.5, 11.6, 1.1, color);
    let mut pb = PathBuilder::new();
    pb.move_to(cx + 6.0, cy - 5.8);
    pb.line_to(cx - 2.6, cy);
    pb.line_to(cx + 6.0, cy + 5.8);
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        paint.anti_alias = true;
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub fn draw_next_icon(pm: &mut Pixmap, cx: f32, cy: f32, color: [u8; 4]) {
    // Optically balanced right-pointing triangle + crisp filled rounded bar
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 6.0, cy - 5.8);
    pb.line_to(cx + 2.6, cy);
    pb.line_to(cx - 6.0, cy + 5.8);
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
        paint.anti_alias = true;
        pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    fill_rounded_rect(pm, cx + 3.7, cy - 5.8, 2.5, 11.6, 1.1, color);
}
