use crate::render::glass::{
    draw_glass_slab, draw_glass_slab_rim, fill_rounded_rect, stroke_rounded_rect, FontEngine,
    Hitbox,
};
use crate::render::widgets::{draw_widget_header, widget_window_size};
use crate::services::controls::SystemSnapshot;
use crate::state::WidgetKind;
use crate::wallpaper::WallpaperCache;
use crate::x11_window::HUB_GUTTER;
use tiny_skia::Pixmap;

#[allow(clippy::too_many_arguments)]
pub fn render_system(
    fonts: &FontEngine,
    wp: &WallpaperCache,
    sys: &SystemSnapshot,
    is_popout: bool,
    hover_id: Option<&str>,
    pressed_id: Option<&str>,
    pointer: Option<(f32, f32)>,
    win_rel_x: f32,
    win_rel_y: f32,
) -> (Pixmap, Vec<Hitbox>) {
    let (ww, wh) = widget_window_size(WidgetKind::System);
    let mut pm = Pixmap::new(ww as u32, wh as u32).unwrap();
    let mut hitboxes = Vec::new();

    let sx = HUB_GUTTER as f32;
    let sy = HUB_GUTTER as f32;
    let sw = (ww - HUB_GUTTER * 2) as f32;
    let sh = (wh - HUB_GUTTER * 2) as f32;

    draw_glass_slab(&mut pm, sx, sy, sw, sh, 26.0, wp, win_rel_x, win_rel_y, pointer);
    let content_y = draw_widget_header(
        &mut pm, fonts, &mut hitboxes, sx, sy, sw, "System", is_popout, hover_id, pressed_id,
    );

    let cx = sx + 16.0;
    let cw = sw - 32.0;

    let ram_frac = if sys.ram_total_gb > 0.01 {
        (sys.ram_used_gb / sys.ram_total_gb).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cpu_frac = (sys.cpu_pct / 100.0).clamp(0.0, 1.0);

    let mut rows = vec![
        ("CPU", format!("{:.0}%", sys.cpu_pct), cpu_frac, [2, 132, 199, 245]),
        (
            "Memory",
            format!("{:.1} / {:.1} GB", sys.ram_used_gb, sys.ram_total_gb),
            ram_frac,
            [22, 163, 74, 245],
        ),
    ];
    if let Some(bat) = sys.battery_pct {
        rows.push(("Battery", format!("{bat}%"), bat as f32 / 100.0, [217, 119, 6, 245]));
    }

    let mut y = content_y + 4.0;
    for (label, value, frac, col) in rows {
        fill_rounded_rect(&mut pm, cx, y, cw, 46.0, 14.0, [255, 255, 255, 190]);
        stroke_rounded_rect(&mut pm, cx, y, cw, 46.0, 14.0, 1.0, [15, 23, 42, 24]);
        fonts.draw_text_opts(
            &mut pm, label, cx + 12.0, y + 16.0, 12.0, true, false,
            [15, 23, 42, 244], false, false, true, false, false,
        );
        fonts.draw_text_opts(
            &mut pm, &value, cx + cw - 12.0, y + 16.0, 11.5, true, true,
            [71, 85, 105, 235], false, true, true, false, false,
        );
        let bx = cx + 12.0;
        let by = y + 32.0;
        let bw = cw - 24.0;
        fill_rounded_rect(&mut pm, bx, by, bw, 6.0, 3.0, [15, 23, 42, 22]);
        if frac > 0.01 {
            fill_rounded_rect(&mut pm, bx, by, (bw * frac).max(6.0), 6.0, 3.0, col);
        }
        y += 54.0;
    }

    fonts.draw_text_opts(
        &mut pm, &format!("Uptime · {}", sys.uptime_str), cx + 4.0, sy + sh - 18.0, 11.0, false, true,
        [100, 116, 139, 225], false, false, true, false, false,
    );

    draw_glass_slab_rim(&mut pm, sx, sy, sw, sh, 26.0);
    (pm, hitboxes)
}
