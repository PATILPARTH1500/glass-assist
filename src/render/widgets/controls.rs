use crate::render::glass::{
    draw_glass_slab, draw_glass_slab_rim, fill_rounded_rect, stroke_rounded_rect, FontEngine,
    Hitbox,
};
use crate::render::widgets::{draw_widget_header, widget_window_size};
use crate::services::controls::SystemSnapshot;
use crate::state::{PinMode, WidgetKind};
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use tiny_skia::Pixmap;

#[allow(clippy::too_many_arguments)]
pub fn render_controls(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    sys: &SystemSnapshot,
    pin_mode: PinMode,
    locked: bool,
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

    draw_glass_slab(&mut pm, sx, sy, sw, sh, 28.0, wp, win_rel_x, win_rel_y, pointer);
    let content_y = draw_widget_header(
        &mut pm, fonts, &mut hitboxes, sx, sy, sw, "Controls", is_popout, hover_id, pressed_id,
    );

    let cx = sx + 16.0;
    let cw = sw - 32.0;

    // Volume control capsule
    let vy = content_y + 4.0;
    fill_rounded_rect(&mut pm, cx, vy, cw, 62.0, 16.0, [255, 255, 255, 20]);
    stroke_rounded_rect(&mut pm, cx, vy, cw, 62.0, 16.0, 1.0, [255, 255, 255, 44]);

    let vol_lbl = if sys.muted {
        "Volume · Muted".into()
    } else {
        format!("Volume · {}%", sys.volume_pct)
    };
    fonts.draw_text_opts(
        &mut pm, &vol_lbl, cx + 12.0, vy + 18.0, 12.0, true, false,
        [255, 255, 255, 236], false, false, true, false, false,
    );

    // Stepper buttons on right: [ - ] [ + ] [ Mute ]
    let mut bx = cx + cw - 10.0;
    for (id, lbl, w) in [
        ("ctrl_mute", if sys.muted { "Unmute" } else { "Mute" }, 54.0),
        ("ctrl_vol_up", "+", 28.0),
        ("ctrl_vol_down", "-", 28.0),
    ] {
        bx -= w;
        let hover = hover_id == Some(id);
        let active = id == "ctrl_mute" && sys.muted;
        fill_rounded_rect(
            &mut pm, bx, vy + 7.0, w, 23.0, 11.5,
            if active { [248, 113, 113, 72] } else { [255, 255, 255, if hover { 52 } else { 28 }] },
        );
        stroke_rounded_rect(&mut pm, bx, vy + 7.0, w, 23.0, 11.5, 1.0, [255, 255, 255, 62]);
        fonts.draw_text_opts(
            &mut pm, lbl, bx + w * 0.5, vy + 18.5, 11.0, true, false,
            [255, 255, 255, 245], true, false, true, false, false,
        );
        hitboxes.push(Hitbox::new(id, bx, vy + 7.0, w, 23.0));
        bx -= 6.0;
    }

    // Volume liquid bar
    let bar_x = cx + 12.0;
    let bar_y = vy + 43.0;
    let bar_w = cw - 24.0;
    fill_rounded_rect(&mut pm, bar_x, bar_y, bar_w, 7.0, 3.5, [0, 0, 0, 74]);
    let vfrac = (sys.volume_pct as f32 / 100.0).clamp(0.0, 1.0);
    if vfrac > 0.01 && !sys.muted {
        fill_rounded_rect(&mut pm, bar_x, bar_y, (bar_w * vfrac).max(7.0), 7.0, 3.5, [96, 200, 255, 242]);
    }

    // 2×2 Quick Assistive Action Tiles
    let grid_y = vy + 74.0;
    let gap = 10.0;
    let tile_w = (cw - gap) * 0.5;
    let tile_h = 54.0;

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
            &mut pm, tx, ty, tile_w, tile_h, 15.0,
            if *active { [96, 200, 255, 52] } else { [255, 255, 255, if hover { 42 } else { 22 }] },
        );
        stroke_rounded_rect(
            &mut pm, tx, ty, tile_w, tile_h, 15.0, 1.0,
            if *active { [125, 211, 252, 145] } else { [255, 255, 255, if hover { 82 } else { 44 }] },
        );
        fonts.draw_text_opts(
            &mut pm, title, tx + 12.0, ty + 20.0, 12.5, true, false,
            [255, 255, 255, 246], false, false, true, false, false,
        );
        fonts.draw_text_opts(
            &mut pm, sub, tx + 12.0, ty + 37.0, 10.5, false, false,
            [255, 255, 255, 165], false, false, true, false, false,
        );
        hitboxes.push(Hitbox::new(*id, tx, ty, tile_w, tile_h));
    }

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, 28.0);
    (pm, hitboxes)
}
