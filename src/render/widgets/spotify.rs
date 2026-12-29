use crate::render::glass::{
    blend_pixel_premul, draw_glass_slab, draw_glass_slab_rim, fill_circle, fill_rounded_rect,
    rounded_rect_path, stroke_circle, stroke_rounded_rect, FontEngine, Hitbox,
};
use crate::render::icons::{draw_next_icon, draw_pause_icon, draw_play_icon, draw_prev_icon, draw_tile_spotify};
use crate::render::widgets::{draw_widget_header, widget_window_size};
use crate::services::mpris::MediaSnapshot;
use crate::state::WidgetKind;
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use tiny_skia::{FillRule, Mask, Pixmap, Transform};

fn fmt_time(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

#[allow(clippy::too_many_arguments)]
pub fn render_spotify(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    media: &MediaSnapshot,
    is_popout: bool,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
    pointer: Option<(f32, f32)>,
    win_rel_x: f32,
    win_rel_y: f32,
) -> (Pixmap, Vec<Hitbox>) {
    let (ww, wh) = widget_window_size(WidgetKind::Spotify);
    let mut pm = Pixmap::new(ww as u32, wh as u32).unwrap();
    let mut hitboxes = Vec::new();

    let sx = HUB_GUTTER as f32;
    let sy = HUB_GUTTER as f32;
    let sw = (ww - HUB_GUTTER * 2) as f32;
    let sh = (wh - HUB_GUTTER * 2) as f32;

    draw_glass_slab(&mut pm, sx, sy, sw, sh, 26.0, wp, win_rel_x, win_rel_y, pointer);

    let header_title = if media.player_bus.is_some() && !media.player_name.is_empty() {
        media.player_name.as_str()
    } else {
        "Spotify"
    };
    let content_y = draw_widget_header(
        &mut pm, fonts, &mut hitboxes, sx, sy, sw, header_title, is_popout, hover_id, pressed_id,
    );

    let cx = sx + 18.0;
    let cw = sw - 36.0;

    if media.player_bus.is_none() || (media.title.is_empty() && !media.playing) {
        let mid_x = sx + sw * 0.5;
        let icon_y = content_y + 44.0;
        fill_circle(&mut pm, mid_x, icon_y, 26.0, [255, 255, 255, 200]);
        stroke_circle(&mut pm, mid_x, icon_y, 26.0, 1.0, [15, 23, 42, 26]);
        draw_tile_spotify(&mut pm, mid_x, icon_y, [15, 23, 42, 225]);

        fonts.draw_text_opts(
            &mut pm, "Nothing playing", mid_x, icon_y + 44.0, 13.5, true, false,
            [15, 23, 42, 244], true, false, true, false, false,
        );
        fonts.draw_text_opts(
            &mut pm, "Play Spotify Desktop or Web", mid_x, icon_y + 64.0, 11.5, false, false,
            [71, 85, 105, 220], true, false, true, false, false,
        );

        let bw = 136.0;
        let bh = 32.0;
        let bx = mid_x - bw * 0.5;
        let by = icon_y + 88.0;
        let hover = hover_id == Some("media_open_spotify");
        fill_rounded_rect(&mut pm, bx, by, bw, bh, 16.0, [22, 163, 74, if hover { 255 } else { 235 }]);
        fonts.draw_text_opts(
            &mut pm, "Open Spotify", mid_x, by + bh * 0.5, 12.5, true, false,
            [255, 255, 255, 255], true, false, true, false, false,
        );
        hitboxes.push(Hitbox::new("media_open_spotify", bx, by, bw, bh));
    } else {
        let art_s = 72.0;
        let art_x = cx;
        let art_y = content_y + 6.0;

        if let Some((aw, ah, ref rgba)) = media.art_rgba_96 {
            blit_rounded_rgba(&mut pm, art_x, art_y, art_s, art_s, 14.0, aw, ah, rgba);
            stroke_rounded_rect(&mut pm, art_x, art_y, art_s, art_s, 14.0, 1.0, [15, 23, 42, 30]);
        } else {
            fill_rounded_rect(&mut pm, art_x, art_y, art_s, art_s, 14.0, [255, 255, 255, 200]);
            stroke_rounded_rect(&mut pm, art_x, art_y, art_s, art_s, 14.0, 1.0, [15, 23, 42, 26]);
            draw_tile_spotify(&mut pm, art_x + art_s * 0.5, art_y + art_s * 0.5, [15, 23, 42, 220]);
        }

        let tx = art_x + art_s + 14.0;
        let max_tw = cw - art_s - 14.0;
        let title_str = if media.title.is_empty() { "Playing" } else { &media.title };
        let title_trunc = fonts.truncate_text(title_str, max_tw, 14.0, true, false);
        fonts.draw_text_opts(
            &mut pm, &title_trunc, tx, art_y + 18.0, 14.0, true, false,
            [15, 23, 42, 248], false, false, true, false, false,
        );

        let artist_str = if media.artist.is_empty() { &media.player_name } else { &media.artist };
        let artist_trunc = fonts.truncate_text(artist_str, max_tw, 12.0, false, false);
        fonts.draw_text_opts(
            &mut pm, &artist_trunc, tx, art_y + 38.0, 12.0, false, false,
            [71, 85, 105, 232], false, false, true, false, false,
        );

        let state_lbl = if media.playing { "Playing" } else { "Paused" };
        fonts.draw_text_opts(
            &mut pm, state_lbl, tx, art_y + 56.0, 10.5, true, true,
            if media.playing { [21, 128, 61, 250] } else { [100, 116, 139, 220] },
            false, false, true, false, false,
        );

        let py = art_y + art_s + 18.0;
        fill_rounded_rect(&mut pm, cx, py, cw, 5.5, 2.75, [15, 23, 42, 24]);
        if media.duration_secs > 0 {
            let frac = (media.position_secs as f32 / media.duration_secs as f32).clamp(0.0, 1.0);
            let fw = (cw * frac).max(6.0);
            fill_rounded_rect(&mut pm, cx, py, fw, 5.5, 2.75, [22, 163, 74, 248]);
        }

        fonts.draw_text_opts(
            &mut pm, &fmt_time(media.position_secs), cx, py + 15.0, 10.0, false, true,
            [100, 116, 139, 225], false, false, true, false, false,
        );
        if media.duration_secs > 0 {
            fonts.draw_text_opts(
                &mut pm, &fmt_time(media.duration_secs), cx + cw, py + 15.0, 10.0, false, true,
                [100, 116, 139, 225], false, true, true, false, false,
            );
        }

        let mid_x = sx + sw * 0.5;
        let ctrl_y = py + 52.0;
        let controls = [
            ("media_prev", mid_x - 62.0, 19.0),
            ("media_play", mid_x, 24.0),
            ("media_next", mid_x + 62.0, 19.0),
        ];
        for (id, bx, br) in controls {
            let hover = hover_id == Some(id);
            let pressed = pressed_id == Some(id);
            let rr = if pressed { br * 0.92 } else { br };
            let is_main = id == "media_play";
            fill_circle(
                &mut pm, bx, ctrl_y, rr,
                if is_main {
                    [15, 23, 42, if hover { 245 } else { 225 }]
                } else {
                    [255, 255, 255, if hover { 242 } else { 190 }]
                },
            );
            stroke_circle(&mut pm, bx, ctrl_y, rr, 1.0, [15, 23, 42, if is_main { 40 } else { 28 }]);
            let col = if is_main { [255, 255, 255, 252] } else { [15, 23, 42, 235] };
            match id {
                "media_prev" => draw_prev_icon(&mut pm, bx, ctrl_y, col),
                "media_next" => draw_next_icon(&mut pm, bx, ctrl_y, col),
                _ if media.playing => draw_pause_icon(&mut pm, bx, ctrl_y, col),
                _ => draw_play_icon(&mut pm, bx + 1.0, ctrl_y, col),
            }
            hitboxes.push(Hitbox::new(id, bx - br, ctrl_y - br, br * 2.0, br * 2.0));
        }
    }

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, 26.0);
    (pm, hitboxes)
}

#[allow(clippy::too_many_arguments)]
fn blit_rounded_rgba(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    src_w: u32,
    src_h: u32,
    src: &[u8],
) {
    let Some(path) = rounded_rect_path(x, y, w, h, r) else {
        return;
    };
    let Some(mut mask) = Mask::new(pm.width(), pm.height()) else {
        return;
    };
    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
    let pw = pm.width() as usize;
    let ph = pm.height() as usize;
    let mdata = mask.data();
    let dst = pm.data_mut();
    let x0 = (x.floor() as isize).max(0) as usize;
    let y0 = (y.floor() as isize).max(0) as usize;
    let x1 = ((x + w).ceil() as usize).min(pw);
    let y1 = ((y + h).ceil() as usize).min(ph);
    for py in y0..y1 {
        let sy = (((py as f32 - y) / h).clamp(0.0, 0.999) * src_h as f32) as usize;
        for px in x0..x1 {
            let ma = mdata[py * pw + px];
            if ma == 0 {
                continue;
            }
            let sx = (((px as f32 - x) / w).clamp(0.0, 0.999) * src_w as f32) as usize;
            let si = (sy * src_w as usize + sx) * 4;
            if si + 3 < src.len() {
                let a = ((src[si + 3] as u32 * ma as u32) / 255) as u8;
                blend_pixel_premul(dst, (py * pw + px) * 4, src[si], src[si + 1], src[si + 2], a);
            }
        }
    }
}
