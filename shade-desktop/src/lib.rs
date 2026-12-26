// The design uses 6.283, and every phone must draw the same picture from the same seed
#![allow(clippy::approx_constant)]

pub mod call;
pub mod design;
pub mod engine;
pub mod mac;
pub mod model;
pub mod panel;
pub mod people;
pub mod pop;
pub mod room;
pub mod settings;
pub mod shade;
pub mod wall;
pub mod welcome;
pub mod window;

use freya::prelude::*;
use freya_core::element::AppComponent;

pub const FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/Onest-400.ttf"),
    include_bytes!("../assets/fonts/Onest-500.ttf"),
    include_bytes!("../assets/fonts/Onest-600.ttf"),
    include_bytes!("../assets/fonts/Onest-700.ttf"),
];

/// macOS thickens text unless an app asks it not to. This only changes Shade.
#[cfg(target_os = "macos")]
pub fn thin_text() {
    use std::ffi::{c_char, c_void};
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFPreferencesCurrentApplication: *const c_void;
        fn CFStringCreateWithCString(alloc: *const c_void, text: *const c_char, encoding: u32) -> *const c_void;
        fn CFNumberCreate(alloc: *const c_void, kind: isize, value: *const c_void) -> *const c_void;
        fn CFPreferencesSetAppValue(key: *const c_void, value: *const c_void, app: *const c_void);
    }
    const UTF8: u32 = 0x0800_0100;
    const INT32: isize = 3;
    let off = 0i32;
    // SAFETY: plain CoreFoundation calls; both objects are made here and kept for as long as the app runs
    unsafe {
        let key = CFStringCreateWithCString(std::ptr::null(), c"AppleFontSmoothing".as_ptr(), UTF8);
        let value = CFNumberCreate(std::ptr::null(), INT32, (&raw const off).cast());
        if !key.is_null() && !value.is_null() { CFPreferencesSetAppValue(key, value, kCFPreferencesCurrentApplication); }
    }
}
#[cfg(not(target_os = "macos"))]
pub fn thin_text() {}

pub fn config(app: impl Into<AppComponent>) -> LaunchConfig {
    thin_text();
    let mut config = LaunchConfig::new().with_default_font("Onest").with_gpu_resource_cache_limit(GpuResourceCacheLimit::from_mb(32));
    for font in FONTS { config = config.with_font("Onest", Bytes::from_static(font)); }
    config.with_window(WindowConfig::new(app).with_title("Shade").with_size(1440., 900.).with_min_size(860., 560.).with_background(design::NIGHT))
}
