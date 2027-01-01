use image::imageops::FilterType;
use image::{ImageBuffer, Rgb};
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::process::Command;
use std::time::UNIX_EPOCH;

/// Low-RAM 1/4-resolution blurred wallpaper cache (480x270 RGB ≈ 388 KB each, < 0.8 MB total).
pub struct WallpaperCache {
    pub mon_w: u32,
    pub mon_h: u32,
    pub cache_w: u32,
    pub cache_h: u32,
    pub core_rgb: Vec<u8>,
    pub rim_rgb: Vec<u8>,
    pub source_key: Option<(PathBuf, u64, String)>,
}

impl WallpaperCache {
    pub fn empty(mon_w: u32, mon_h: u32) -> Self {
        Self {
            mon_w: mon_w.max(1),
            mon_h: mon_h.max(1),
            cache_w: 0,
            cache_h: 0,
            core_rgb: Vec::new(),
            rim_rgb: Vec::new(),
            source_key: None,
        }
    }

    pub fn from_rgb_image(
        rgb: &[u8],
        img_w: u32,
        img_h: u32,
        mon_w: u32,
        mon_h: u32,
        mode: &str,
    ) -> Self {
        let mon_w = mon_w.max(1);
        let mon_h = mon_h.max(1);
        let cache_w = (mon_w / 4).max(64);
        let cache_h = (mon_h / 4).max(36);

        let Some(src) = ImageBuffer::<Rgb<u8>, Vec<u8>>::from_raw(img_w, img_h, rgb.to_vec())
        else {
            return Self::empty(mon_w, mon_h);
        };

        let fitted = fit_to_target(&src, cache_w, cache_h, mode);
        let mut core = fitted.into_raw();

        // Smooth Gaussian-like blur for clean frosted white backdrop (no liquid refraction rim)
        box_blur_rgb(&mut core, cache_w as usize, cache_h as usize, 10);
        enhance_rgb(&mut core, 1.12, 1.05, 1.02);

        Self {
            mon_w,
            mon_h,
            cache_w,
            cache_h,
            core_rgb: core,
            rim_rgb: Vec::new(),
            source_key: None,
        }
    }

    pub fn load_from_gnome(mon_w: u32, mon_h: u32) -> Self {
        let (path, mode) = match get_gnome_wallpaper_path() {
            Some(v) => v,
            None => return Self::empty(mon_w, mon_h),
        };
        let mtime = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let (iw, ih, raw) = {
            let Ok(dyn_img) = image::open(&path) else {
                return Self::empty(mon_w, mon_h);
            };
            let rgb_img = dyn_img.to_rgb8();
            let (w, h) = rgb_img.dimensions();
            (w, h, rgb_img.into_raw())
        };
        let mut cache = Self::from_rgb_image(&raw, iw, ih, mon_w, mon_h, &mode);
        drop(raw);
        #[cfg(target_os = "linux")]
        unsafe {
            libc::malloc_trim(0);
        }
        cache.source_key = Some((path, mtime, mode));
        cache
    }

    pub fn refresh_if_changed(&mut self, mon_w: u32, mon_h: u32) -> bool {
        let Some((path, mode)) = get_gnome_wallpaper_path() else {
            return false;
        };
        let mtime = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = (path, mtime, mode);
        if self.mon_w == mon_w && self.mon_h == mon_h && self.source_key.as_ref() == Some(&key) {
            return false;
        }
        *self = Self::load_from_gnome(mon_w, mon_h);
        true
    }

    pub fn byte_size(&self) -> usize {
        self.core_rgb.len() + self.rim_rgb.len()
    }

    #[inline]
    pub fn sample_core(&self, mx: f32, my: f32) -> Option<[u8; 3]> {
        self.sample_buf(&self.core_rgb, mx, my)
    }

    #[inline]
    pub fn sample_rim(&self, mx: f32, my: f32) -> Option<[u8; 3]> {
        self.sample_buf(&self.core_rgb, mx, my)
    }

    #[inline]
    fn sample_buf(&self, buf: &[u8], mx: f32, my: f32) -> Option<[u8; 3]> {
        if self.cache_w == 0 || self.cache_h == 0 || buf.is_empty() {
            return None;
        }
        let fx = (mx / self.mon_w as f32).clamp(0.0, 1.0) * (self.cache_w - 1) as f32;
        let fy = (my / self.mon_h as f32).clamp(0.0, 1.0) * (self.cache_h - 1) as f32;
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(self.cache_w as usize - 1);
        let y1 = (y0 + 1).min(self.cache_h as usize - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let stride = self.cache_w as usize * 3;

        let i00 = y0 * stride + x0 * 3;
        let i10 = y0 * stride + x1 * 3;
        let i01 = y1 * stride + x0 * 3;
        let i11 = y1 * stride + x1 * 3;

        let mut out = [0u8; 3];
        for c in 0..3 {
            let a = buf[i00 + c] as f32 * (1.0 - tx) + buf[i10 + c] as f32 * tx;
            let b = buf[i01 + c] as f32 * (1.0 - tx) + buf[i11 + c] as f32 * tx;
            out[c] = (a * (1.0 - ty) + b * ty).clamp(0.0, 255.0) as u8;
        }
        Some(out)
    }
}

fn fit_to_target(
    src: &ImageBuffer<Rgb<u8>, Vec<u8>>,
    tw: u32,
    th: u32,
    mode: &str,
) -> ImageBuffer<Rgb<u8>, Vec<u8>> {
    let (sw, sh) = src.dimensions();
    if mode == "stretched" {
        return image::imageops::resize(src, tw, th, FilterType::Triangle);
    }
    if mode == "scaled" {
        let scale = (tw as f32 / sw as f32).min(th as f32 / sh as f32);
        let nw = ((sw as f32 * scale).round() as u32).max(1);
        let nh = ((sh as f32 * scale).round() as u32).max(1);
        let resized = image::imageops::resize(src, nw, nh, FilterType::Triangle);
        let mut out = ImageBuffer::from_pixel(tw, th, Rgb([16, 20, 28]));
        image::imageops::overlay(&mut out, &resized, ((tw - nw) / 2) as i64, ((th - nh) / 2) as i64);
        return out;
    }
    // GNOME 'zoom' (cover)
    let scale = (tw as f32 / sw as f32).max(th as f32 / sh as f32);
    let nw = ((sw as f32 * scale).round() as u32).max(tw);
    let nh = ((sh as f32 * scale).round() as u32).max(th);
    let resized = image::imageops::resize(src, nw, nh, FilterType::Triangle);
    let lx = (nw - tw) / 2;
    let ty = (nh - th) / 2;
    image::imageops::crop_imm(&resized, lx, ty, tw, th).to_image()
}

fn box_blur_rgb(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    if radius == 0 || w < 2 || h < 2 {
        return;
    }
    let mut tmp = vec![0u8; buf.len()];
    for _ in 0..3 {
        // Horizontal pass
        let win = (radius * 2 + 1) as u32;
        for y in 0..h {
            let row = y * w * 3;
            let mut sum = [0u32; 3];
            for dx in -(radius as isize)..=(radius as isize) {
                let x = dx.clamp(0, (w - 1) as isize) as usize;
                for c in 0..3 {
                    sum[c] += buf[row + x * 3 + c] as u32;
                }
            }
            for x in 0..w {
                for c in 0..3 {
                    tmp[row + x * 3 + c] = (sum[c] / win) as u8;
                }
                let x_sub = (x as isize - radius as isize).max(0) as usize;
                let x_add = (x + radius + 1).min(w - 1);
                for c in 0..3 {
                    sum[c] = sum[c] + buf[row + x_add * 3 + c] as u32 - buf[row + x_sub * 3 + c] as u32;
                }
            }
        }
        // Vertical pass
        for x in 0..w {
            let mut sum = [0u32; 3];
            for dy in -(radius as isize)..=(radius as isize) {
                let y = dy.clamp(0, (h - 1) as isize) as usize;
                let idx = (y * w + x) * 3;
                for c in 0..3 {
                    sum[c] += tmp[idx + c] as u32;
                }
            }
            for y in 0..h {
                let idx = (y * w + x) * 3;
                for c in 0..3 {
                    buf[idx + c] = (sum[c] / win) as u8;
                }
                let y_sub = (y as isize - radius as isize).max(0) as usize;
                let y_add = (y + radius + 1).min(h - 1);
                let i_sub = (y_sub * w + x) * 3;
                let i_add = (y_add * w + x) * 3;
                for c in 0..3 {
                    sum[c] = sum[c] + tmp[i_add + c] as u32 - tmp[i_sub + c] as u32;
                }
            }
        }
    }
}

fn enhance_rgb(buf: &mut [u8], saturation: f32, brightness: f32, contrast: f32) {
    for px in buf.chunks_exact_mut(3) {
        let r = px[0] as f32;
        let g = px[1] as f32;
        let b = px[2] as f32;
        let luma = 0.299 * r + 0.587 * g + 0.114 * b;
        let sr = luma + (r - luma) * saturation;
        let sg = luma + (g - luma) * saturation;
        let sb = luma + (b - luma) * saturation;
        let cr = ((sr - 128.0) * contrast + 128.0) * brightness;
        let cg = ((sg - 128.0) * contrast + 128.0) * brightness;
        let cb = ((sb - 128.0) * contrast + 128.0) * brightness;
        px[0] = cr.clamp(0.0, 255.0) as u8;
        px[1] = cg.clamp(0.0, 255.0) as u8;
        px[2] = cb.clamp(0.0, 255.0) as u8;
    }
}

#[cfg(target_os = "linux")]
fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Some(s.trim_matches('\'').to_string())
}

#[cfg(target_os = "linux")]
fn get_gnome_wallpaper_path() -> Option<(PathBuf, String)> {
    let scheme = gsettings_get("org.gnome.desktop.interface", "color-scheme")
        .unwrap_or_else(|| "default".into());
    let key = if scheme == "prefer-dark" {
        "picture-uri-dark"
    } else {
        "picture-uri"
    };
    let uri = gsettings_get("org.gnome.desktop.background", key)
        .filter(|s| !s.is_empty())
        .or_else(|| gsettings_get("org.gnome.desktop.background", "picture-uri"))?;
    let mode = gsettings_get("org.gnome.desktop.background", "picture-options")
        .unwrap_or_else(|| "zoom".into());

    let raw_path = uri.strip_prefix("file://")?;
    let decoded = percent_decode(raw_path);
    let path = PathBuf::from(decoded);
    if path.is_file() {
        Some((path, mode))
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn get_gnome_wallpaper_path() -> Option<(PathBuf, String)> {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut buf = [0u16; 520];
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if !ok {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    if path.is_file() {
        Some((path, "zoom".into()))
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wallpaper_cache_uses_quarter_res_under_1mb() {
        let img = vec![120u8; 320 * 180 * 3];
        let cache = WallpaperCache::from_rgb_image(&img, 320, 180, 1920, 1080, "zoom");
        assert_eq!(cache.cache_w, 480);
        assert_eq!(cache.cache_h, 270);
        assert!(cache.byte_size() < 1_000_000, "bytes={}", cache.byte_size());
        let px = cache.sample_core(960.0, 540.0).unwrap();
        assert!(px[0] > 50);
    }
}
