//! Windows-side window-size policy.
//!
//! The login screen is a fixed-size window: while it is showing, the window
//! proc clamps `WM_GETMINMAXINFO` to the size the window opened with and
//! ignores maximize commands / title-bar double-clicks. When the main app
//! takes over (or on another OS) the original proc runs untouched.

#[cfg(target_os = "windows")]
mod imp {
    use std::mem::zeroed;
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};

    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GetWindowRect, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        GWLP_WNDPROC, MINMAXINFO, SC_MAXIMIZE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SW_RESTORE,
        WM_GETMINMAXINFO, WM_NCLBUTTONDBLCLK, WM_SYSCOMMAND, WNDPROC,
    };

    static INSTALLED: AtomicBool = AtomicBool::new(false);
    static LOCKED: AtomicBool = AtomicBool::new(false);
    static OLD_PROC: AtomicIsize = AtomicIsize::new(0);
    static HWND_VALUE: AtomicIsize = AtomicIsize::new(0);
    static INIT_W: AtomicI32 = AtomicI32::new(0);
    static INIT_H: AtomicI32 = AtomicI32::new(0);

    fn hwnd_of(window: &Window) -> Option<HWND> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    unsafe extern "system" fn login_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let locked = LOCKED.load(Ordering::SeqCst);
        if locked {
            match msg {
                // Maximize via system menu / Win+Up / aero snap.
                WM_SYSCOMMAND if ((wparam as u32) & 0xFFF0) == SC_MAXIMIZE => return 0,
                // Double-click on the custom header.
                WM_NCLBUTTONDBLCLK => return 0,
                _ => {}
            }
        }

        let old = OLD_PROC.load(Ordering::SeqCst);
        let result = if old != 0 {
            let proc: WNDPROC = std::mem::transmute(old);
            CallWindowProcW(proc, hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        };

        if locked && msg == WM_GETMINMAXINFO {
            let w = INIT_W.load(Ordering::SeqCst);
            let h = INIT_H.load(Ordering::SeqCst);
            if w > 0 && h > 0 {
                let info = &mut *(lparam as *mut MINMAXINFO);
                info.ptMaxTrackSize.x = w;
                info.ptMaxTrackSize.y = h;
                info.ptMaxSize.x = w;
                info.ptMaxSize.y = h;
            }
        }
        result
    }

    fn ensure_installed(window: &mut Window) {
        if INSTALLED.load(Ordering::SeqCst) {
            return;
        }
        let Some(hwnd) = hwnd_of(window) else { return };
        let mut rect: RECT = unsafe { zeroed() };
        if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
            return;
        }
        INIT_W.store(rect.right - rect.left, Ordering::SeqCst);
        INIT_H.store(rect.bottom - rect.top, Ordering::SeqCst);
        HWND_VALUE.store(hwnd as isize, Ordering::SeqCst);
        let new_proc = login_wndproc as usize as isize;
        let old = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, new_proc) };
        OLD_PROC.store(old, Ordering::SeqCst);
        INSTALLED.store(true, Ordering::SeqCst);
    }

    pub fn sync_login_lock(window: &mut Window, locked: bool) {
        ensure_installed(window);
        let was = LOCKED.swap(locked, Ordering::SeqCst);
        if locked && !was {
            let hwnd = HWND_VALUE.load(Ordering::SeqCst) as HWND;
            let w = INIT_W.load(Ordering::SeqCst);
            let h = INIT_H.load(Ordering::SeqCst);
            if !hwnd.is_null() && w > 0 && h > 0 {
                unsafe {
                    // Coming back from a maximized/resized main window: restore
                    // the login window to the size it opened with.
                    ShowWindow(hwnd, SW_RESTORE);
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        0,
                        0,
                        w,
                        h,
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use gpui_kit::Window;

    pub fn sync_login_lock(_window: &mut Window, _locked: bool) {}
}

pub use imp::sync_login_lock;
