use crate::render::glass::{
    draw_arc, draw_glass_slab, draw_glass_slab_rim, draw_line, fill_circle, fill_rounded_rect,
    stroke_circle, stroke_rounded_rect, FontEngine, Hitbox,
};
use crate::render::icons::{
    draw_collapse_ball_icon, draw_lock_icon, draw_pin_icon, draw_tile_checklist,
    draw_tile_controls, draw_tile_focus, draw_tile_iphone, draw_tile_spotify, draw_tile_system,
};
use crate::state::{PinMode, WidgetKind};
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use chrono::Local;
use std::f32::consts::PI;
use tiny_skia::Pixmap;

pub const MENU_SLAB_W: f32 = 280.0;
pub const MENU_SLAB_H: f32 = 292.0;
pub const MENU_WIN_W: i32 = MENU_SLAB_W as i32 + HUB_GUTTER * 2; // 320
pub const MENU_WIN_H: i32 = MENU_SLAB_H as i32 + HUB_GUTTER * 2; // 332

pub struct MenuRenderInput<'a> {
    pub daily_done: usize,
    pub daily_total: usize,
    pub unread_iphone: usize,
    pub iphone_connected: bool,
    pub media_playing: bool,
    pub focus_running: bool,
    pub locked: bool,
    pub pin_mode: PinMode,
    pub hover_id: Option<&'a str>,
    pub pressed_id: Option<&'a str>,
    pub pointer: Option<(f32, f32)>,
    pub win_rel_x: f32,
    pub win_rel_y: f32,
}

/// Renders the clean iPhone AssistiveTouch–style 2×3 Liquid Glass Hub Menu.
pub fn render_menu(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    input: &MenuRenderInput<'_>,
) -> (Pixmap, Vec<Hitbox>) {
    let mut pm = Pixmap::new(MENU_WIN_W as u32, MENU_WIN_H as u32).unwrap();
    let mut hitboxes = Vec::new();

    let sx = HUB_GUTTER as f32;
    let sy = HUB_GUTTER as f32;
    let sw = MENU_SLAB_W;
    let sh = MENU_SLAB_H;
    let r = 30.0;

    draw_glass_slab(&mut pm, sx, sy, sw, sh, r, wp, input.win_rel_x, input.win_rel_y, input.pointer);

    // Header drag zone (buttons registered after take priority)
    let header_h = 46.0;
    hitboxes.push(Hitbox::new("header_drag", sx, sy, sw, header_h));

    let date_str = Local::now().format("%a, %b %-d").to_string();
    fonts.draw_text_opts(
        &mut pm,
        &date_str,
        sx + 20.0,
        sy + 26.0,
        13.5,
        true,
        false,
        [255, 255, 255, 242],
        false,
        false,
        true,
        true,
        false,
    );

    // Header compact buttons: Pin, Lock, Collapse-to-Ball
    let btn_r = 12.0;
    let btn_y = sy + 26.0;
    let right_x = sx + sw - 18.0;
    let buttons = [
        ("pin_btn", right_x - btn_r * 5.0 - 12.0, input.pin_mode == PinMode::Top),
        ("lock_btn", right_x - btn_r * 3.0 - 6.0, input.locked),
        ("collapse_btn", right_x - btn_r, false),
    ];

    for (id, bx, active) in buttons {
        let hover = input.hover_id == Some(id);
        let pressed = input.pressed_id == Some(id);
        let cr_rad = if pressed { btn_r * 0.92 } else { btn_r };
        let bg_a = if active { 68 } else if hover { 54 } else { 26 };
        let rim_a = if active { 126 } else if hover { 92 } else { 54 };
        fill_circle(&mut pm, bx, btn_y, cr_rad, [255, 255, 255, bg_a]);
        stroke_circle(&mut pm, bx, btn_y, cr_rad, 1.0, [255, 255, 255, rim_a]);
        let ic = [255, 255, 255, if active || hover { 248 } else { 205 }];
        match id {
            "pin_btn" => draw_pin_icon(&mut pm, bx, btn_y, ic),
            "lock_btn" => draw_lock_icon(&mut pm, bx, btn_y, input.locked, ic),
            _ => draw_collapse_ball_icon(&mut pm, bx, btn_y, ic),
        }
        hitboxes.push(Hitbox::new(id, bx - btn_r, btn_y - btn_r, btn_r * 2.0, btn_r * 2.0));
    }

    draw_line(&mut pm, sx + 18.0, sy + 48.0, sx + sw - 18.0, sy + 48.0, 1.0, [255, 255, 255, 26]);

    // 2×3 AssistiveTouch circular tile grid
    let cols = 3usize;
    let col_w = (sw - 28.0) / cols as f32;
    let grid_top = sy + 64.0;
    let row_h = 94.0;
    let tile_r = 28.0;

    for (idx, kind) in WidgetKind::ALL.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let cx = sx + 14.0 + col_w * (col as f32 + 0.5);
        let cy = grid_top + row as f32 * row_h + tile_r;
        let id = format!("open:{}", kind.key());
        let hover = input.hover_id == Some(id.as_str());
        let pressed = input.pressed_id == Some(id.as_str());
        let rr = if pressed { tile_r * 0.92 } else if hover { tile_r * 1.04 } else { tile_r };

        // Circular Liquid Glass tile orb
        fill_circle(&mut pm, cx, cy, rr, [255, 255, 255, if hover { 52 } else { 28 }]);
        stroke_circle(&mut pm, cx, cy, rr, 1.1, [255, 255, 255, if hover { 128 } else { 66 }]);

        // Subtle top inner glass highlight arc
        draw_arc(&mut pm, cx, cy, rr - 1.5, -PI * 0.82, PI * 0.64, 1.1, [255, 255, 255, 76]);

        let icon_col = [255, 255, 255, 240];
        match kind {
            WidgetKind::Checklist => {
                draw_tile_checklist(&mut pm, cx, cy, icon_col);
                if input.daily_total > 0 && input.daily_done > 0 {
                    let frac = input.daily_done as f32 / input.daily_total as f32;
                    draw_arc(&mut pm, cx, cy, rr - 1.5, -PI * 0.5, 2.0 * PI * frac, 2.2, [74, 222, 128, 245]);
                }
            }
            WidgetKind::Spotify => {
                draw_tile_spotify(&mut pm, cx, cy, icon_col);
                if input.media_playing {
                    fill_circle(&mut pm, cx + rr * 0.68, cy - rr * 0.68, 4.5, [74, 222, 128, 255]);
                }
            }
            WidgetKind::Iphone => {
                draw_tile_iphone(&mut pm, cx, cy, icon_col);
                if input.unread_iphone > 0 {
                    let bx = cx + rr * 0.68;
                    let by = cy - rr * 0.68;
                    fill_circle(&mut pm, bx, by, 7.5, [255, 88, 88, 255]);
                    let txt = if input.unread_iphone > 9 {
                        "9+".into()
                    } else {
                        input.unread_iphone.to_string()
                    };
                    fonts.draw_text_opts(
                        &mut pm, &txt, bx, by, 9.5, true, true, [255, 255, 255, 255],
                        true, false, true, false, false,
                    );
                } else if input.iphone_connected {
                    fill_circle(&mut pm, cx + rr * 0.68, cy - rr * 0.68, 4.2, [96, 200, 255, 245]);
                }
            }
            WidgetKind::Focus => {
                draw_tile_focus(&mut pm, cx, cy, icon_col);
                if input.focus_running {
                    stroke_circle(&mut pm, cx, cy, rr - 1.5, 2.0, [96, 200, 255, 240]);
                }
            }
            WidgetKind::Controls => draw_tile_controls(&mut pm, cx, cy, icon_col),
            WidgetKind::System => draw_tile_system(&mut pm, cx, cy, icon_col),
        }

        // Clean 1-word label centered underneath
        fonts.draw_text_opts(
            &mut pm,
            kind.short_label(),
            cx,
            cy + tile_r + 14.0,
            11.5,
            false,
            false,
            [255, 255, 255, if hover { 252 } else { 216 }],
            true,
            false,
            true,
            true,
            false,
        );

        hitboxes.push(Hitbox::new(
            id,
            cx - tile_r - 8.0,
            cy - tile_r - 4.0,
            (tile_r + 8.0) * 2.0,
            tile_r * 2.0 + 26.0,
        ));
    }

    // Minimal AssistiveTouch home-pill footer (tapping collapses to ball)
    let pill_w = 108.0;
    let pill_h = 22.0;
    let pill_x = sx + (sw - pill_w) * 0.5;
    let pill_y = sy + sh - 34.0;
    let home_hover = input.hover_id == Some("collapse_home");
    fill_rounded_rect(
        &mut pm,
        pill_x,
        pill_y,
        pill_w,
        pill_h,
        11.0,
        [255, 255, 255, if home_hover { 44 } else { 22 }],
    );
    stroke_rounded_rect(
        &mut pm,
        pill_x,
        pill_y,
        pill_w,
        pill_h,
        11.0,
        1.0,
        [255, 255, 255, if home_hover { 92 } else { 44 }],
    );
    let summary = format!("{}/{} daily", input.daily_done, input.daily_total);
    fonts.draw_text_opts(
        &mut pm,
        &summary,
        pill_x + pill_w * 0.5,
        pill_y + pill_h * 0.5,
        10.5,
        true,
        true,
        [255, 255, 255, 224],
        true,
        false,
        true,
        false,
        false,
    );
    hitboxes.push(Hitbox::new("collapse_home", pill_x, pill_y, pill_w, pill_h));

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, r);
    (pm, hitboxes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_menu_renders_all_six_widget_hitboxes() {
        let fonts = FontEngine::new();
        let wp = WallpaperCache::empty(1920, 1080);
        let (pm, hits) = render_menu(
            &fonts,
            &wp,
            &MenuRenderInput {
                daily_done: 3,
                daily_total: 6,
                unread_iphone: 1,
                iphone_connected: true,
                media_playing: true,
                focus_running: false,
                locked: false,
                pin_mode: PinMode::Top,
                hover_id: None,
                pressed_id: None,
                pointer: None,
                win_rel_x: 100.0,
                win_rel_y: 100.0,
            },
        );
        for k in WidgetKind::ALL {
            let expected = format!("open:{}", k.key());
            assert!(hits.iter().any(|h| h.id == expected), "missing {expected}");
        }
        assert!(pm.pixel(MENU_WIN_W as u32 / 2, MENU_WIN_H as u32 / 2).unwrap().alpha() > 180);
    }
}
