pub mod checklist;
pub mod controls;
pub mod focus;
pub mod iphone;
pub mod spotify;
pub mod system;

use crate::render::glass::{
    draw_line, fill_circle, stroke_circle, FontEngine, Hitbox,
};
use crate::render::icons::{
    draw_back_icon, draw_close_icon, draw_collapse_ball_icon, draw_popout_icon,
};
use crate::state::WidgetKind;
use crate::x11_window::HUB_GUTTER;
use tiny_skia::Pixmap;

pub fn widget_window_size(kind: WidgetKind) -> (i32, i32) {
    let (sw, sh) = match kind {
        WidgetKind::Checklist => (364, 498),
        WidgetKind::Spotify => (336, 268),
        WidgetKind::Iphone => (348, 376),
        WidgetKind::Focus => (320, 326),
        WidgetKind::Controls => (320, 274),
        WidgetKind::System => (320, 254),
    };
    (sw + HUB_GUTTER * 2, sh + HUB_GUTTER * 2)
}

/// Shared clean Liquid Glass widget header:
/// - In Hub mode: `← Back` + Title on left; `↗ Pop-out` + `⊖ Ball` on right.
/// - In Pop-out mode: Title on left; `× Close` on right.
#[allow(clippy::too_many_arguments)]
pub fn draw_widget_header(
    pm: &mut Pixmap,
    fonts: &FontEngine,
    hitboxes: &mut Vec<Hitbox>,
    sx: f32,
    sy: f32,
    sw: f32,
    title: &str,
    is_popout: bool,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
) -> f32 {
    let header_h = 46.0;
    hitboxes.push(Hitbox::new("header_drag", sx, sy, sw, header_h));

    let cy = sy + 24.0;
    let btn_r = 12.0;

    let title_x = if !is_popout {
        let bx = sx + 18.0 + btn_r;
        let hover = hover_id == Some("back_menu");
        let pressed = pressed_id == Some("back_menu");
        let rr = if pressed { btn_r * 0.92 } else { btn_r };
        fill_circle(pm, bx, cy, rr, [255, 255, 255, if hover { 54 } else { 24 }]);
        stroke_circle(pm, bx, cy, rr, 1.0, [255, 255, 255, if hover { 98 } else { 52 }]);
        draw_back_icon(pm, bx, cy, [255, 255, 255, if hover { 250 } else { 218 }]);
        hitboxes.push(Hitbox::new("back_menu", bx - btn_r, cy - btn_r, btn_r * 2.0, btn_r * 2.0));
        sx + 50.0
    } else {
        sx + 20.0
    };

    fonts.draw_text_opts(
        pm,
        title,
        title_x,
        cy,
        14.0,
        true,
        false,
        [255, 255, 255, 246],
        false,
        false,
        true,
        true,
        false,
    );

    let right_x = sx + sw - 18.0;
    if is_popout {
        let bx = right_x - btn_r;
        let hover = hover_id == Some("close_popout");
        let pressed = pressed_id == Some("close_popout");
        let rr = if pressed { btn_r * 0.92 } else { btn_r };
        fill_circle(pm, bx, cy, rr, [255, 255, 255, if hover { 56 } else { 24 }]);
        stroke_circle(pm, bx, cy, rr, 1.0, [255, 255, 255, if hover { 100 } else { 52 }]);
        draw_close_icon(pm, bx, cy, [255, 255, 255, 230]);
        hitboxes.push(Hitbox::new("close_popout", bx - btn_r, cy - btn_r, btn_r * 2.0, btn_r * 2.0));
    } else {
        let collapse_x = right_x - btn_r;
        let pop_x = collapse_x - btn_r * 2.0 - 6.0;
        for (id, bx) in [("popout_btn", pop_x), ("collapse_btn", collapse_x)] {
            let hover = hover_id == Some(id);
            let pressed = pressed_id == Some(id);
            let rr = if pressed { btn_r * 0.92 } else { btn_r };
            fill_circle(pm, bx, cy, rr, [255, 255, 255, if hover { 54 } else { 24 }]);
            stroke_circle(pm, bx, cy, rr, 1.0, [255, 255, 255, if hover { 98 } else { 52 }]);
            let col = [255, 255, 255, if hover { 250 } else { 215 }];
            if id == "popout_btn" {
                draw_popout_icon(pm, bx, cy, col);
            } else {
                draw_collapse_ball_icon(pm, bx, cy, col);
            }
            hitboxes.push(Hitbox::new(id, bx - btn_r, cy - btn_r, btn_r * 2.0, btn_r * 2.0));
        }
    }

    let div_y = sy + header_h;
    draw_line(pm, sx + 16.0, div_y, sx + sw - 16.0, div_y, 1.0, [255, 255, 255, 26]);
    div_y + 10.0
}
