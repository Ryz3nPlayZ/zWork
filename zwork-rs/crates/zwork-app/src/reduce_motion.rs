//! Whether the system asks for less motion. The main app follows `prefers-reduced-motion`;
//! here GPUI's `with_animation` and gpui-kit's transitions follow `App::reduce_motion`,
//! which nothing sets unless the app reads the system setting and passes it on.

/// macOS: Accessibility › Display › Reduce motion.
#[cfg(target_os = "macos")]
pub fn system_wants_less() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "com.apple.universalaccess", "reduceMotion"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
}

/// Windows: Settings › Accessibility › Visual effects › Animation effects.
#[cfg(windows)]
pub fn system_wants_less() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut animate: windows_sys::core::BOOL = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer it is given.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut animate as *mut windows_sys::core::BOOL).cast(), 0) };
    ok != 0 && animate == 0
}

/// Linux: GNOME's (and most GTK desktops') "Animations" switch.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn system_wants_less() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "false")
}
