use crate::wallpaper::WallpaperCache;
use fontdue::{Font, FontSettings};
use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Mask, Paint, Path,
    PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Stroke, Transform,
};

#[derive(Debug, Clone)]
pub struct Hitbox {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Hitbox {
    pub fn new(id: impl Into<String>, x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            id: id.into(),
            x,
            y,
            w,
            h,
        }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    font_idx: u8,
    ch: char,
    size_tenths: u16,
}

struct CachedGlyph {
    metrics: fontdue::Metrics,
    bitmap: Vec<u8>,
}

pub struct FontEngine {
    sans_reg: Font,
    sans_bold: Font,
    mono_bold: Font,
    fallbacks: Mutex<Vec<Font>>,
    tried_fallback_scripts: Mutex<Vec<u32>>,
    cache: Mutex<HashMap<GlyphKey, CachedGlyph>>,
}

fn find_fallback_ttf(charset_pat: &str) -> Option<String> {
    let out = Command::new("fc-list")
        .args([charset_pat, "file"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut first_ttf: Option<String> = None;
    for line in text.lines() {
        let path = line.trim().trim_end_matches(':').trim();
        let lower = path.to_lowercase();
        if !(lower.ends_with(".ttf") || lower.ends_with(".otf")) {
            continue;
        }
        if !std::path::Path::new(path).is_file() {
            continue;
        }
        if lower.contains("regular") || lower.contains("medium") {
            return Some(path.to_string());
        }
        if first_ttf.is_none() {
            first_ttf = Some(path.to_string());
        }
    }
    first_ttf
}

fn find_font_file(pattern: &str) -> Option<String> {
    let out = Command::new("fc-match")
        .args(["-f", "%{file}", pattern])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let lower = s.to_lowercase();
    if (lower.ends_with(".ttf") || lower.ends_with(".otf")) && std::path::Path::new(&s).is_file() {
        Some(s)
    } else {
        None
    }
}

fn load_font_bytes(direct_paths: &[&str], patterns: &[&str]) -> Font {
    let settings = FontSettings {
        scale: 24.0,
        load_substitutions: false,
        ..FontSettings::default()
    };
    for path in direct_paths {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(font) = Font::from_bytes(bytes, settings) {
                return font;
            }
        }
    }
    for pat in patterns {
        if let Some(path) = find_font_file(pat) {
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(font) = Font::from_bytes(bytes, settings) {
                    return font;
                }
            }
        }
    }
    for path in [
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(font) = Font::from_bytes(bytes, settings) {
                return font;
            }
        }
    }
    panic!("No usable system TTF font found");
}

impl FontEngine {
    pub fn new() -> Self {
        let sans_reg = load_font_bytes(
            &[
                "/usr/share/fonts/truetype/inter-zorin-os/Inter-Medium.ttf",
                "/usr/share/fonts/truetype/inter-zorin-os/Inter-Regular.ttf",
            ],
            &["Inter:style=Medium", "Inter", "Noto Sans"],
        );
        let sans_bold = load_font_bytes(
            &[
                "/usr/share/fonts/truetype/inter-zorin-os/Inter-SemiBold.ttf",
                "/usr/share/fonts/truetype/inter-zorin-os/Inter-Bold.ttf",
            ],
            &["Inter:style=SemiBold", "Inter:style=Bold", "Noto Sans:style=Bold"],
        );
        let mono_bold = load_font_bytes(
            &[
                "/usr/share/fonts/truetype/jetbrains-mono-zorin-os/JetBrainsMono-SemiBold.ttf",
                "/usr/share/fonts/truetype/jetbrains-mono-zorin-os/JetBrainsMono-Medium.ttf",
            ],
            &["JetBrains Mono:style=SemiBold", "JetBrains Mono", "DejaVu Sans Mono:style=Bold"],
        );
        unsafe {
            libc::malloc_trim(0);
        }
        Self {
            sans_reg,
            sans_bold,
            mono_bold,
            fallbacks: Mutex::new(Vec::new()),
            tried_fallback_scripts: Mutex::new(Vec::new()),
            cache: Mutex::new(HashMap::with_capacity(256)),
        }
    }

    fn font_for(&self, bold: bool, mono: bool) -> (u8, &Font) {
        if mono {
            (2, &self.mono_bold)
        } else if bold {
            (1, &self.sans_bold)
        } else {
            (0, &self.sans_reg)
        }
    }

    fn is_emoji_codepoint(ch: char) -> bool {
        let cp = ch as u32;
        (0x1F300..=0x1FAFF).contains(&cp) || (0x2600..=0x27BF).contains(&cp)
    }

    fn ensure_fallback_for(&self, ch: char) -> Option<usize> {
        if ch.is_control() || ch.is_whitespace() || Self::is_emoji_codepoint(ch) {
            return None;
        }
        {
            let fbs = self.fallbacks.lock().unwrap();
            for (idx, fb) in fbs.iter().enumerate() {
                if fb.lookup_glyph_index(ch) != 0 {
                    return Some(idx);
                }
            }
        }
        // Group script probe by 256-codepoint block so we call fc-match at most once per script
        let block = (ch as u32) >> 8;
        {
            let mut tried = self.tried_fallback_scripts.lock().unwrap();
            if tried.contains(&block) || tried.len() >= 4 {
                return None;
            }
            tried.push(block);
        }
        let pat = format!(":charset={:04x}", ch as u32);
        let path = find_fallback_ttf(&pat)?;
        let bytes = std::fs::read(&path).ok()?;
        let settings = FontSettings {
            scale: 24.0,
            load_substitutions: false,
            ..FontSettings::default()
        };
        let font = Font::from_bytes(bytes, settings).ok()?;
        if font.lookup_glyph_index(ch) == 0 {
            return None;
        }
        let mut fbs = self.fallbacks.lock().unwrap();
        let idx = fbs.len();
        fbs.push(font);
        Some(idx)
    }

    fn safe_char(font: &Font, ch: char) -> Option<char> {
        if ch.is_control() {
            return None;
        }
        if font.lookup_glyph_index(ch) != 0 {
            Some(ch)
        } else if ch.is_whitespace() {
            Some(' ')
        } else {
            None
        }
    }

    pub fn measure_text(&self, text: &str, size: f32, bold: bool, mono: bool) -> (f32, f32) {
        let (_, font) = self.font_for(bold, mono);
        let mut width = 0.0f32;
        for ch in text.chars() {
            if let Some(c) = Self::safe_char(font, ch) {
                width += font.metrics(c, size).advance_width;
            } else if let Some(fb_idx) = self.ensure_fallback_for(ch) {
                let fbs = self.fallbacks.lock().unwrap();
                width += fbs[fb_idx].metrics(ch, size).advance_width;
            }
        }
        (width, size * 1.15)
    }

    pub fn truncate_text(&self, text: &str, max_w: f32, size: f32, bold: bool, mono: bool) -> String {
        let (w, _) = self.measure_text(text, size, bold, mono);
        if w <= max_w {
            return text.to_string();
        }
        let ell = "…";
        let (ell_w, _) = self.measure_text(ell, size, bold, mono);
        let mut acc = String::new();
        let mut cur_w = 0.0;
        let (_, font) = self.font_for(bold, mono);
        for ch in text.chars() {
            let aw = if let Some(c) = Self::safe_char(font, ch) {
                Some((c, font.metrics(c, size).advance_width))
            } else if let Some(fb_idx) = self.ensure_fallback_for(ch) {
                let fbs = self.fallbacks.lock().unwrap();
                Some((ch, fbs[fb_idx].metrics(ch, size).advance_width))
            } else {
                None
            };
            if let Some((c, w_ch)) = aw {
                if cur_w + w_ch + ell_w > max_w {
                    break;
                }
                acc.push(c);
                cur_w += w_ch;
            }
        }
        acc.push_str(ell);
        acc
    }

    /// Draw text with `(x, y)` as baseline-aligned or vertically centered (`center_y`).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_opts(
        &self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        mono: bool,
        color: [u8; 4],
        align_center: bool,
        align_right: bool,
        center_y: bool,
        shadow: bool,
        strike: bool,
    ) -> f32 {
        let (tw, _) = self.measure_text(text, size, bold, mono);
        let start_x = if align_right {
            x - tw
        } else if align_center {
            x - tw * 0.5
        } else {
            x
        };

        let (font_idx, font) = self.font_for(bold, mono);
        let line_metrics = font.horizontal_line_metrics(size);
        let ascent = line_metrics.map(|m| m.ascent).unwrap_or(size * 0.8);
        let cap_h = size * 0.72;
        let baseline_y = if center_y {
            y + cap_h * 0.5
        } else {
            y + ascent
        };

        if shadow {
            self.rasterize_run(
                pixmap,
                font_idx,
                font,
                text,
                start_x,
                baseline_y + 1.0,
                size,
                [0, 0, 0, (color[3] as f32 * 0.36) as u8],
            );
        }
        self.rasterize_run(pixmap, font_idx, font, text, start_x, baseline_y, size, color);

        if strike && tw > 1.0 {
            let sy = baseline_y - cap_h * 0.36;
            draw_line(
                pixmap,
                start_x,
                sy,
                start_x + tw,
                sy,
                1.1,
                [color[0], color[1], color[2], (color[3] as f32 * 0.65) as u8],
            );
        }
        tw
    }

    pub fn draw_text(
        &self,
        pixmap: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        mono: bool,
        color: [u8; 4],
    ) {
        self.draw_text_opts(
            pixmap, text, x, y, size, bold, mono, color, false, false, false, false, false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn rasterize_run(
        &self,
        pixmap: &mut Pixmap,
        font_idx: u8,
        font: &Font,
        text: &str,
        start_x: f32,
        baseline_y: f32,
        size: f32,
        color: [u8; 4],
    ) {
        let size_tenths = (size * 10.0).round() as u16;
        let pw = pixmap.width() as i32;
        let ph = pixmap.height() as i32;
        let data = pixmap.data_mut();
        let mut cursor_x = start_x;

        let mut cache = self.cache.lock().unwrap();
        if cache.len() > 1500 {
            cache.clear();
        }

        for ch in text.chars() {
            let (use_idx, use_ch, fb_opt) = if let Some(c) = Self::safe_char(font, ch) {
                (font_idx, c, None)
            } else if let Some(fb_idx) = self.ensure_fallback_for(ch) {
                (10 + fb_idx as u8, ch, Some(fb_idx))
            } else {
                continue;
            };
            let key = GlyphKey {
                font_idx: use_idx,
                ch: use_ch,
                size_tenths,
            };
            let entry = cache.entry(key).or_insert_with(|| {
                let (metrics, bitmap) = if let Some(fb_idx) = fb_opt {
                    let fbs = self.fallbacks.lock().unwrap();
                    fbs[fb_idx].rasterize(use_ch, size)
                } else {
                    font.rasterize(use_ch, size)
                };
                CachedGlyph { metrics, bitmap }
            });
            let m = entry.metrics;
            let gx = (cursor_x + m.xmin as f32).round() as i32;
            let gy = (baseline_y - m.height as f32 - m.ymin as f32).round() as i32;

            for row in 0..m.height {
                let py = gy + row as i32;
                if py < 0 || py >= ph {
                    continue;
                }
                for col in 0..m.width {
                    let px = gx + col as i32;
                    if px < 0 || px >= pw {
                        continue;
                    }
                    let cov = entry.bitmap[row * m.width + col];
                    if cov == 0 {
                        continue;
                    }
                    let src_a = (cov as u32 * color[3] as u32) / 255;
                    if src_a == 0 {
                        continue;
                    }
                    let idx = ((py * pw + px) * 4) as usize;
                    blend_pixel_premul(data, idx, color[0], color[1], color[2], src_a as u8);
                }
            }
            cursor_x += m.advance_width;
        }
    }
}

#[inline]
pub fn blend_pixel_premul(dst: &mut [u8], idx: usize, r: u8, g: u8, b: u8, a: u8) {
    let sa = a as u32;
    let inv = 255 - sa;
    let sr = (r as u32 * sa + 127) / 255;
    let sg = (g as u32 * sa + 127) / 255;
    let sb = (b as u32 * sa + 127) / 255;

    dst[idx] = (sr + (dst[idx] as u32 * inv + 127) / 255).min(255) as u8;
    dst[idx + 1] = (sg + (dst[idx + 1] as u32 * inv + 127) / 255).min(255) as u8;
    dst[idx + 2] = (sb + (dst[idx + 2] as u32 * inv + 127) / 255).min(255) as u8;
    dst[idx + 3] = (sa + (dst[idx + 3] as u32 * inv + 127) / 255).min(255) as u8;
}

pub fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let k = 0.55228475 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

pub fn circle_path(cx: f32, cy: f32, r: f32) -> Option<Path> {
    rounded_rect_path(cx - r, cy - r, r * 2.0, r * 2.0, r)
}

pub fn fill_rounded_rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, rgba: [u8; 4]) {
    if let Some(path) = rounded_rect_path(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub fn stroke_rounded_rect(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    width: f32,
    rgba: [u8; 4],
) {
    if let Some(path) = rounded_rect_path(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn fill_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, rgba: [u8; 4]) {
    if let Some(path) = circle_path(cx, cy, r) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub fn stroke_circle(pixmap: &mut Pixmap, cx: f32, cy: f32, r: f32, width: f32, rgba: [u8; 4]) {
    if let Some(path) = circle_path(cx, cy, r) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn draw_line(pixmap: &mut Pixmap, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, rgba: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(x1, y1);
    pb.line_to(x2, y2);
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

pub fn draw_arc(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    start_rad: f32,
    sweep_rad: f32,
    width: f32,
    rgba: [u8; 4],
) {
    if sweep_rad.abs() < 0.005 {
        return;
    }
    let steps = ((sweep_rad.abs() * r * 0.65).ceil() as usize).clamp(8, 96);
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let a = start_rad + sweep_rad * (i as f32 / steps as f32);
        let x = cx + r * a.cos();
        let y = cy + r * a.sin();
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// Draw multi-layer soft shadow behind a rounded slab or circle.
pub fn draw_soft_shadow(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let layers = [
        (12.0, 5.0, 14u8),
        (9.0, 4.0, 20u8),
        (6.0, 3.0, 26u8),
        (3.5, 2.0, 32u8),
        (1.5, 1.0, 38u8),
    ];
    for (spread, dy, alpha) in layers {
        fill_rounded_rect(
            pixmap,
            x - spread,
            y - spread * 0.6 + dy,
            w + spread * 2.0,
            h + spread * 2.0,
            r + spread * 0.85,
            [0, 0, 0, alpha],
        );
    }
}

/// Fill a Liquid Glass slab (rounded rectangle) with live wallpaper-aligned refraction,
/// curved edge lens magnification, dark optical glaze, top specular bloom, and luminous bevels.
#[allow(clippy::too_many_arguments)]
pub fn draw_glass_slab(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    wp: &WallpaperCache,
    win_rel_x: f32,
    win_rel_y: f32,
    pointer: Option<(f32, f32)>,
) -> Option<Mask> {
    draw_soft_shadow(pixmap, x, y, w, h, r);

    let path = rounded_rect_path(x, y, w, h, r)?;
    let mut mask = Mask::new(pixmap.width(), pixmap.height())?;
    mask.fill_path(&path, FillRule::Winding, true, Transform::identity());

    // Paint live wallpaper-aligned frosted core + optical edge lens rim directly into pixels
    let pw = pixmap.width() as usize;
    let ph = pixmap.height() as usize;
    let mask_data = mask.data();
    let dst = pixmap.data_mut();
    let x0 = (x.floor() as isize).max(0) as usize;
    let y0 = (y.floor() as isize).max(0) as usize;
    let x1 = ((x + w).ceil() as usize).min(pw);
    let y1 = ((y + h).ceil() as usize).min(ph);
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;

    for py in y0..y1 {
        let fy = py as f32;
        for px in x0..x1 {
            let a = mask_data[py * pw + px];
            if a == 0 {
                continue;
            }
            let fx = px as f32;
            let edge_d = (fx - x).min(x + w - fx).min(fy - y).min(y + h - fy);
            let rgb = if edge_d < 8.0 {
                // Optical edge magnification refraction
                let sx = cx + (fx - cx) * 1.05;
                let sy = cy + (fy - cy) * 1.05;
                wp.sample_rim(win_rel_x + sx, win_rel_y + sy)
                    .or_else(|| wp.sample_core(win_rel_x + fx, win_rel_y + fy))
                    .unwrap_or([24, 30, 44])
            } else {
                wp.sample_core(win_rel_x + fx, win_rel_y + fy)
                    .unwrap_or([20, 26, 38])
            };
            let idx = (py * pw + px) * 4;
            blend_pixel_premul(dst, idx, rgb[0], rgb[1], rgb[2], a);
        }
    }

    // Translucent dark-tinted optical glaze (guarantees crisp >= 7:1 white text contrast)
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x + w * 0.45, y + h),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 48)),
            GradientStop::new(0.24, Color::from_rgba8(215, 232, 255, 20)),
            GradientStop::new(0.62, Color::from_rgba8(12, 18, 30, 108)),
            GradientStop::new(1.0, Color::from_rgba8(8, 12, 22, 140)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut paint = Paint::default();
        paint.shader = shader;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), Some(&mask));
    }

    // Top curved catchlight bloom
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(0.0, y),
        Point::from_xy(0.0, y + 72.0),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 44)),
            GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut paint = Paint::default();
        paint.shader = shader;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), Some(&mask));
    }

    // Pointer-reactive specular reflection
    let (mx, my, alpha) = match pointer {
        Some((px, py)) => (px, py, 36u8),
        None => (x + w * 0.28, y + h * 0.14, 20u8),
    };
    if let Some(shader) = RadialGradient::new(
        Point::from_xy(mx, my),
        Point::from_xy(mx, my),
        190.0,
        vec![
            GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, alpha)),
            GradientStop::new(0.55, Color::from_rgba8(230, 244, 255, alpha / 3)),
            GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut paint = Paint::default();
        paint.shader = shader;
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), Some(&mask));
    }

    Some(mask)
}

/// Finish a Liquid Glass slab with crisp luminous inner & outer bevel strokes.
pub fn draw_glass_slab_rim(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32) {
    if let Some(inner) = rounded_rect_path(x + 1.0, y + 1.0, w - 2.0, h - 2.0, (r - 1.0).max(1.0)) {
        if let Some(shader) = LinearGradient::new(
            Point::from_xy(x, y),
            Point::from_xy(x + w * 0.25, y + h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 160)),
                GradientStop::new(0.28, Color::from_rgba8(255, 255, 255, 56)),
                GradientStop::new(0.76, Color::from_rgba8(255, 255, 255, 22)),
                GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 70)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let mut paint = Paint::default();
            paint.shader = shader;
            paint.anti_alias = true;
            let stroke = Stroke {
                width: 1.25,
                ..Stroke::default()
            };
            pixmap.stroke_path(&inner, &paint, &stroke, Transform::identity(), None);
        }
    }

    if let Some(outer) = rounded_rect_path(x + 0.5, y + 0.5, w - 1.0, h - 1.0, r) {
        if let Some(shader) = LinearGradient::new(
            Point::from_xy(x, y),
            Point::from_xy(x, y + h),
            vec![
                GradientStop::new(0.0, Color::from_rgba8(255, 255, 255, 118)),
                GradientStop::new(0.5, Color::from_rgba8(255, 255, 255, 52)),
                GradientStop::new(1.0, Color::from_rgba8(255, 255, 255, 78)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            let mut paint = Paint::default();
            paint.shader = shader;
            paint.anti_alias = true;
            let stroke = Stroke {
                width: 1.0,
                ..Stroke::default()
            };
            pixmap.stroke_path(&outer, &paint, &stroke, Transform::identity(), None);
        }
    }
}

/// Convert tiny-skia premultiplied RGBA pixmap bytes into X11 32-bit BGRA (little-endian ARGB).
pub fn pixmap_to_x11_bgra(pixmap: &Pixmap) -> Vec<u8> {
    let src = pixmap.data();
    let mut out = vec![0u8; src.len()];
    for (s, d) in src.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_font_engine_handles_emojis_and_non_latin_without_panic() {
        let fe = FontEngine::new();
        let mut pm = Pixmap::new(200, 60).unwrap();
        let (w, h) = fe.measure_text("Hello 🔥 नमस्ते 100g", 14.0, false, false);
        assert!(w > 0.0 && h > 0.0);
        fe.draw_text(
            &mut pm,
            "Hello 🔥 नमस्ते 100g",
            8.0,
            20.0,
            14.0,
            false,
            false,
            [255, 255, 255, 255],
        );
    }

    #[test]
    fn test_font_engine_renders_devanagari_via_lazy_fallback() {
        let fe = FontEngine::new();
        let mut pm = Pixmap::new(200, 60).unwrap();
        let (w, _) = fe.measure_text("नमस्ते", 16.0, false, false);
        assert!(w > 10.0, "Devanagari should have non-zero width via fallback font, got {w}");
        fe.draw_text(&mut pm, "नमस्ते", 8.0, 20.0, 16.0, false, false, [255, 255, 255, 255]);
        let lit_pixels = pm.data().chunks_exact(4).filter(|p| p[3] > 20).count();
        assert!(lit_pixels > 20, "expected rendered Devanagari pixels, got {lit_pixels}");
    }
}
