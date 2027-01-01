use glass_assist::render::ball::{render_ball, BallRenderInput};
use glass_assist::render::glass::FontEngine;
use glass_assist::render::menu::{render_menu, MenuRenderInput};
use glass_assist::render::widgets::checklist::render_checklist;
use glass_assist::render::widgets::focus::render_focus;
use glass_assist::render::widgets::iphone::render_iphone;
use glass_assist::render::widgets::spotify::render_spotify;
use glass_assist::services::ancs::{AncsSnapshot, AncsStatus, PhoneNotification};
use glass_assist::services::mpris::MediaSnapshot;
use glass_assist::state::{current_week_key, today_key, AppState, DayProgress, FocusTimerState, PinMode};
use glass_assist::wallpaper::WallpaperCache;
use image::imageops::FilterType;
use image::{ImageBuffer, Rgba};
use std::path::Path;

fn overlay_premul(canvas: &mut ImageBuffer<Rgba<u8>, Vec<u8>>, pm: &tiny_skia::Pixmap, ox: i32, oy: i32) {
    let cw = canvas.width() as i32;
    let ch = canvas.height() as i32;
    let pw = pm.width() as i32;
    let ph = pm.height() as i32;
    let src = pm.data();
    for y in 0..ph {
        let dy = oy + y;
        if dy < 0 || dy >= ch { continue; }
        for x in 0..pw {
            let dx = ox + x;
            if dx < 0 || dx >= cw { continue; }
            let si = ((y * pw + x) * 4) as usize;
            let sa = src[si + 3] as u32;
            if sa == 0 { continue; }
            let dst = canvas.get_pixel_mut(dx as u32, dy as u32);
            let inv = 255 - sa;
            // src is premultiplied RGBA; dst is opaque wallpaper
            dst[0] = (src[si] as u32 + (dst[0] as u32 * inv + 127) / 255).min(255) as u8;
            dst[1] = (src[si + 1] as u32 + (dst[1] as u32 * inv + 127) / 255).min(255) as u8;
            dst[2] = (src[si + 2] as u32 + (dst[2] as u32 * inv + 127) / 255).min(255) as u8;
            dst[3] = 255;
        }
    }
}

fn main() {
    let wp = WallpaperCache::load_from_gnome(1920, 1080);
    let fonts = FontEngine::new();

    let mut bg = if let Ok(img) = image::open("/home/parth/.config/background") {
        let rgb = img.to_rgb8();
        let (sw, sh) = rgb.dimensions();
        let scale = (1920.0 / sw as f32).max(1080.0 / sh as f32);
        let nw = (sw as f32 * scale).round() as u32;
        let nh = (sh as f32 * scale).round() as u32;
        let resized = image::imageops::resize(&rgb, nw, nh, FilterType::Triangle);
        let fitted = image::imageops::crop_imm(&resized, (nw - 1920) / 2, (nh - 1080) / 2, 1920, 1080).to_image();
        let crop = image::imageops::crop_imm(&fitted, 720, 0, 1200, 920).to_image();
        ImageBuffer::from_fn(1200, 920, |x, y| {
            let p = crop.get_pixel(x, y);
            Rgba([p[0], p[1], p[2], 255])
        })
    } else {
        ImageBuffer::from_pixel(1200, 920, Rgba([18, 24, 38, 255]))
    };

    let mut st = AppState::default();
    st.days.insert(today_key(), DayProgress {
        protein: 75, steps: 10, study: 4.5, gym: true, noporn: true, sleep: false, ..Default::default()
    });
    st.weeks.insert(current_week_key(), 6);

    let (ball_pm, _) = render_ball(&wp, &BallRenderInput {
        daily_done: 3, daily_total: 6, unread_iphone: 2, media_playing: true, focus_running: false,
        hover: false, pressed: false, win_rel_x: 740.0, win_rel_y: 30.0,
    });
    overlay_premul(&mut bg, &ball_pm, 20, 30);

    let (menu_pm, _) = render_menu(&fonts, &wp, &MenuRenderInput {
        daily_done: 3, daily_total: 6, unread_iphone: 2, iphone_connected: true,
        media_playing: true, focus_running: false, locked: false, pin_mode: PinMode::Top,
        hover_id: Some("open:checklist"), pressed_id: None, pointer: None,
        win_rel_x: 720.0 + 130.0, win_rel_y: 20.0,
    });
    overlay_premul(&mut bg, &menu_pm, 130, 20);

    let edit = glass_assist::render::widgets::checklist::ChecklistEditState::default();
    let (chk_pm, _) = render_checklist(&fonts, &wp, &st, &edit, 0, false, false, None, None, None, 720.0 + 470.0, 10.0);
    overlay_premul(&mut bg, &chk_pm, 470, 10);

    let media = MediaSnapshot {
        player_bus: Some("org.mpris.MediaPlayer2.spotify".into()),
        player_name: "Spotify".into(),
        title: "Blinding Lights".into(),
        artist: "The Weeknd".into(),
        album: "After Hours".into(),
        playing: true,
        can_go_next: true,
        can_go_prev: true,
        position_secs: 92,
        duration_secs: 200,
        art_url: String::new(),
        art_rgba_96: None,
    };
    let (sp_pm, _) = render_spotify(&fonts, &wp, &media, true, None, None, None, 720.0 + 20.0, 380.0);
    overlay_premul(&mut bg, &sp_pm, 20, 380);

    let ancs = AncsSnapshot {
        status: AncsStatus::Connected { device_name: "Parth's iPhone 11".into() },
        notifications: vec![
            PhoneNotification {
                uid: 1, app_id: "net.whatsapp.WhatsApp".into(), app_name: "WhatsApp".into(),
                title: "Aarav".into(), subtitle: String::new(),
                message: "Gym at 7pm today?".into(), timestamp: "04:22".into(), unread: true,
            },
            PhoneNotification {
                uid: 2, app_id: "com.apple.MobileSMS".into(), app_name: "Messages".into(),
                title: "Bank Alert".into(), subtitle: String::new(),
                message: "OTP 482910 for login verification".into(), timestamp: "04:15".into(), unread: false,
            },
        ],
    };
    let (ip_pm, _) = render_iphone(&fonts, &wp, &ancs, 0, false, None, None, None, 720.0 + 470.0, 520.0);
    overlay_premul(&mut bg, &ip_pm, 470, 520);

    let mut timer = FocusTimerState::default();
    timer.set_preset(50);
    timer.remaining_secs = 34 * 60 + 18;
    timer.running = true;
    let (fc_pm, _) = render_focus(&fonts, &wp, &timer, 4.5, false, None, None, None, 720.0 + 830.0, 20.0);
    overlay_premul(&mut bg, &fc_pm, 830, 20);

    let out = Path::new("/home/parth/.gemini/antigravity/brain/02fc3cb2-92a4-426d-8e5e-8d368fa76403/scratch/rust-suite-preview.png");
    bg.save(out).unwrap();
    println!("PREVIEW_OK: {}", out.display());
}
