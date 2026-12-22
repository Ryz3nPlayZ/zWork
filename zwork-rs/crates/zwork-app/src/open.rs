//! The one place that hands something to the system to open. Links come from
//! news feeds, mail and services, so each kind has its own checked door.

use std::ffi::OsStr;
use std::path::Path;

/// A web address in the browser. Anything but http and https is refused: other
/// kinds of address can start programs.
pub fn open_url(url: &str) -> Result<(), String> {
    launch(web_address(url)?.as_str().as_ref())
}

/// A file or folder on this computer, in its usual app.
pub fn open_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || !path.exists() {
        return Err("That file isn't there anymore.".into());
    }
    launch(path.as_os_str())
}

/// A page of System Settings on a Mac.
pub fn open_mac_settings(pane: &'static str) -> Result<(), String> {
    if !pane.starts_with("x-apple.systempreferences:") {
        return Err("That isn't a settings page.".into());
    }
    launch(pane.as_ref())
}

/// The address, parsed and written out again, which also escapes quotes and spaces.
fn web_address(url: &str) -> Result<reqwest::Url, String> {
    reqwest::Url::parse(url.trim())
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
        .ok_or_else(|| "That link isn't a web address, so zWork didn't open it.".into())
}

/// Straight to the system, never through a command line that could read the
/// text as a command.
#[cfg(target_os = "windows")]
fn launch(target: &OsStr) -> Result<(), String> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let target = HSTRING::from(target);
    // SAFETY: both strings outlive the call. Above 32 means it worked.
    let code = unsafe { ShellExecuteW(None, w!("open"), &target, PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    if code.0 as usize > 32 { Ok(()) } else { Err("Windows couldn't open that.".into()) }
}

#[cfg(not(target_os = "windows"))]
fn launch(target: &OsStr) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut child = std::process::Command::new(program).arg(target).spawn().map_err(|e| format!("Couldn't open that: {e}"))?;
    // Collect it when it ends, so it doesn't stay behind as a finished process.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_open_as_links() {
        for bad in [
            "file:///etc/passwd", "/etc/passwd", "C:\\Windows\\System32\\calc.exe", "\\\\server\\share\\a.exe",
            "javascript:alert(1)", "ms-msdt:/id", "search-ms:query=a", "vscode://x", "mailto:a@b.c", "-a Calculator", "", "http://",
        ] {
            assert!(web_address(bad).is_err(), "{bad}");
        }
        assert_eq!(web_address(" https://x.com/a?b=1&c=2 ").unwrap().as_str(), "https://x.com/a?b=1&c=2");
        assert!(web_address("http://127.0.0.1:8799/api/files/page/x/").is_ok());
        let evil = web_address("https://x.com/\"&calc&\"").unwrap();
        assert!(!evil.as_str().contains('"'), "{evil}");
        let evil = web_address("https://x.com/?q=\"&calc&\" %PATH%").unwrap();
        assert!(!evil.as_str().contains(['"', ' ']), "{evil}");
    }
}
