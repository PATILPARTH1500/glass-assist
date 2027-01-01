pub mod render;
pub mod services;
pub mod state;
pub mod wallpaper;

#[cfg(target_os = "linux")]
pub mod x11_window;

#[cfg(target_os = "windows")]
pub mod win_window;
#[cfg(target_os = "windows")]
pub use win_window as x11_window;
