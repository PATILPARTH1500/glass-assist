use crate::render::glass::{
    draw_glass_slab, draw_glass_slab_rim, fill_circle, fill_rounded_rect, stroke_circle,
    stroke_rounded_rect, FontEngine, Hitbox,
};
use crate::render::icons::{draw_close_icon, draw_tile_iphone};
use crate::render::widgets::{draw_widget_header, widget_window_size};
use crate::services::ancs::{AncsSnapshot, AncsStatus};
use crate::state::WidgetKind;
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use tiny_skia::Pixmap;

#[allow(clippy::too_many_arguments)]
pub fn render_iphone(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    ancs: &AncsSnapshot,
    scroll_idx: usize,
    is_popout: bool,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
    pointer: Option<(f32, f32)>,
    win_rel_x: f32,
    win_rel_y: f32,
) -> (Pixmap, Vec<Hitbox>) {
    let (ww, wh) = widget_window_size(WidgetKind::Iphone);
    let mut pm = Pixmap::new(ww as u32, wh as u32).unwrap();
    let mut hitboxes = Vec::new();

    let sx = HUB_GUTTER as f32;
    let sy = HUB_GUTTER as f32;
    let sw = (ww - HUB_GUTTER * 2) as f32;
    let sh = (wh - HUB_GUTTER * 2) as f32;

    draw_glass_slab(&mut pm, sx, sy, sw, sh, 26.0, wp, win_rel_x, win_rel_y, pointer);
    let content_y = draw_widget_header(
        &mut pm, fonts, &mut hitboxes, sx, sy, sw, "iPhone 11", is_popout, hover_id, pressed_id,
    );

    let cx = sx + 16.0;
    let cw = sw - 32.0;

    let (status_lbl, dot_col) = match &ancs.status {
        AncsStatus::Connected { device_name } => (format!("Connected · {device_name}"), [22, 163, 74, 255]),
        AncsStatus::Advertising => ("Bluetooth ready · Waiting for iPhone".into(), [2, 132, 199, 255]),
        AncsStatus::Disconnected(msg) => (msg.clone(), [220, 38, 38, 255]),
    };

    fill_rounded_rect(&mut pm, cx, content_y, cw, 26.0, 13.0, [255, 255, 255, 195]);
    stroke_rounded_rect(&mut pm, cx, content_y, cw, 26.0, 13.0, 1.0, [15, 23, 42, 24]);
    fill_circle(&mut pm, cx + 12.0, content_y + 13.0, 3.8, dot_col);
    let st_trunc = fonts.truncate_text(&status_lbl, cw - 28.0, 11.0, true, false);
    fonts.draw_text_opts(
        &mut pm, &st_trunc, cx + 22.0, content_y + 13.0, 11.0, true, false,
        [51, 65, 85, 240], false, false, true, false, false,
    );

    let body_y = content_y + 36.0;

    if ancs.notifications.is_empty() {
        let mid_x = sx + sw * 0.5;
        fill_circle(&mut pm, mid_x, body_y + 34.0, 24.0, [255, 255, 255, 200]);
        stroke_circle(&mut pm, mid_x, body_y + 34.0, 24.0, 1.0, [15, 23, 42, 26]);
        draw_tile_iphone(&mut pm, mid_x, body_y + 34.0, [15, 23, 42, 224]);

        if matches!(ancs.status, AncsStatus::Connected { .. }) {
            fonts.draw_text_opts(
                &mut pm, "No new notifications", mid_x, body_y + 78.0, 13.0, true, false,
                [15, 23, 42, 244], true, false, true, false, false,
            );
            fonts.draw_text_opts(
                &mut pm, "Live alerts from your iPhone appear here", mid_x, body_y + 98.0, 11.0, false, false,
                [71, 85, 105, 220], true, false, true, false, false,
            );
        } else {
            #[cfg(target_os = "windows")]
            let (setup_title, steps) = (
                "Connect iPhone via Phone Link",
                [
                    "1. Open Microsoft Phone Link & pair iPhone",
                    "2. Enable Notifications in Phone Link settings",
                    "3. Allow app notifications in Windows Settings",
                ],
            );
            #[cfg(not(target_os = "windows"))]
            let (setup_title, steps) = (
                "Pair iPhone 11 via Bluetooth",
                [
                    "1. Pair iPhone 11 in Zorin Bluetooth Settings",
                    "2. On iPhone: Settings > Bluetooth > PARTH (i)",
                    "3. Enable Share System Notifications",
                ],
            );
            fonts.draw_text_opts(
                &mut pm, setup_title, mid_x, body_y + 76.0, 13.0, true, false,
                [15, 23, 42, 246], true, false, true, false, false,
            );
            let card_y = body_y + 96.0;
            fill_rounded_rect(&mut pm, cx, card_y, cw, 82.0, 14.0, [255, 255, 255, 185]);
            stroke_rounded_rect(&mut pm, cx, card_y, cw, 82.0, 14.0, 1.0, [15, 23, 42, 24]);
            for (i, line) in steps.iter().enumerate() {
                fonts.draw_text_opts(
                    &mut pm, line, cx + 12.0, card_y + 18.0 + i as f32 * 22.0, 11.0, false, false,
                    [51, 65, 85, 238], false, false, true, false, false,
                );
            }
        }
    } else {
        let card_h = 56.0;
        let gap = 7.0;
        let start = scroll_idx.min(ancs.notifications.len().saturating_sub(1));
        for (slot, n) in ancs.notifications.iter().skip(start).take(4).enumerate() {
            let cy = body_y + slot as f32 * (card_h + gap);
            fill_rounded_rect(
                &mut pm, cx, cy, cw, card_h, 14.0,
                if n.unread { [2, 132, 199, 24] } else { [255, 255, 255, 190] },
            );
            stroke_rounded_rect(
                &mut pm, cx, cy, cw, card_h, 14.0, 1.0,
                if n.unread { [2, 132, 199, 88] } else { [15, 23, 42, 24] },
            );

            let meta = format!("{} · {}", n.app_name, n.timestamp);
            fonts.draw_text_opts(
                &mut pm, &meta, cx + 11.0, cy + 13.0, 10.0, true, false,
                [3, 105, 161, 242], false, false, true, false, false,
            );

            let ttl = fonts.truncate_text(&n.title, cw - 42.0, 12.0, true, false);
            fonts.draw_text_opts(
                &mut pm, &ttl, cx + 11.0, cy + 28.0, 12.0, true, false,
                [15, 23, 42, 248], false, false, true, false, false,
            );

            let msg = fonts.truncate_text(&n.message, cw - 26.0, 11.0, false, false);
            fonts.draw_text_opts(
                &mut pm, &msg, cx + 11.0, cy + 44.0, 11.0, false, false,
                [71, 85, 105, 232], false, false, true, false, false,
            );

            let dx = cx + cw - 16.0;
            let dy = cy + 16.0;
            let did = format!("ancs_dismiss:{}", n.uid);
            let dhover = hover_id == Some(did.as_str());
            fill_circle(&mut pm, dx, dy, 9.5, [15, 23, 42, if dhover { 32 } else { 14 }]);
            draw_close_icon(&mut pm, dx, dy, [51, 65, 85, 230]);
            hitboxes.push(Hitbox::new(did, dx - 10.0, dy - 10.0, 20.0, 20.0));
        }

        let fy = sy + sh - 22.0;
        fonts.draw_text_opts(
            &mut pm, &format!("{} alerts", ancs.notifications.len()), cx + 2.0, fy, 10.5, false, true,
            [100, 116, 139, 225], false, false, true, false, false,
        );

        let clr_w = 72.0;
        let clr_x = cx + cw - clr_w;
        let clr_hover = hover_id == Some("ancs_clear");
        if clr_hover {
            fill_rounded_rect(&mut pm, clr_x, fy - 10.0, clr_w, 20.0, 10.0, [15, 23, 42, 18]);
        }
        fonts.draw_text_opts(
            &mut pm, "Clear feed", clr_x + clr_w * 0.5, fy, 11.0, true, false,
            [71, 85, 105, if clr_hover { 248 } else { 205 }], true, false, true, false, false,
        );
        hitboxes.push(Hitbox::new("ancs_clear", clr_x, fy - 10.0, clr_w, 20.0));
    }

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, 26.0);
    (pm, hitboxes)
}
