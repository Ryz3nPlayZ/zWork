//! One zWork per data folder: opening it again brings the running one forward
//! instead of starting a second one on the same chats.

use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

/// Longer than the running app may take to open, or to save and close.
pub const WAIT: Duration = Duration::from_secs(10);

/// zWork is already open on this folder.
#[derive(Debug, PartialEq)]
pub enum Open {
    /// Its window is in front now.
    Shown,
    /// It doesn't answer.
    Stuck,
}

/// Held for as long as the app runs. The system lets go of the lock however it ends.
pub struct Single {
    _lock: Option<File>,
    /// Each one is another start asking for the window; `shown` answers it.
    pub calls: async_channel::Receiver<TcpStream>,
}

/// `wait` is how long an open zWork gets to answer or close.
pub fn claim(dir: &Path, wait: Duration) -> Result<Single, Open> {
    let _ = std::fs::create_dir_all(dir);
    let port_file = dir.join("app.port");
    // Without emptying it: Windows may refuse that while another zWork holds the lock.
    let lock = match File::options().write(true).create(true).truncate(false).open(dir.join("app.lock")) {
        Ok(file) => {
            let give_up = std::time::Instant::now() + wait;
            loop {
                match file.try_lock() {
                    Ok(()) => break Some(file),
                    Err(TryLockError::WouldBlock) => {
                        // No answer: that one is closing, so its lock is free in a moment.
                        if show_running(&port_file) {
                            return Err(Open::Shown);
                        }
                        if std::time::Instant::now() > give_up {
                            return Err(Open::Stuck);
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    // A folder that can't lock files must not keep zWork from opening.
                    Err(TryLockError::Error(_)) => break None,
                }
            }
        }
        Err(_) => None,
    };
    let (tx, calls) = async_channel::unbounded();
    if let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) {
        if let Ok(addr) = listener.local_addr() {
            let _ = std::fs::write(&port_file, addr.port().to_string());
        }
        std::thread::spawn(move || {
            for call in listener.incoming().flatten() {
                if tx.send_blocking(call).is_err() {
                    break;
                }
            }
        });
    }
    Ok(Single { _lock: lock, calls })
}

/// Tells the other start that the window is in front.
pub fn shown(mut call: TcpStream) {
    let _ = call.write_all(b"1");
}

/// For the person who opened zWork while the first one hangs.
pub fn say_stuck() {
    eprintln!("zWork is already open but doesn't answer");
    // Linux has no dialog of its own here.
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("zWork is already open")
        .set_description("It isn't responding right now. Give it a minute, then open zWork again. If that doesn't help, restart your computer.")
        .show();
}

fn show_running(port_file: &Path) -> bool {
    let Some(port) = std::fs::read_to_string(port_file).ok().and_then(|p| p.trim().parse::<u16>().ok()) else { return false };
    // Windows only lets the app the person just started hand over the front spot.
    #[cfg(target_os = "windows")]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
        AllowSetForegroundWindow(ASFW_ANY);
    }
    let Ok(mut call) = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_secs(1)) else { return false };
    let _ = call.set_read_timeout(Some(Duration::from_secs(1)));
    call.read(&mut [0u8; 1]).is_ok_and(|n| n == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_start_shows_the_first_and_a_later_one_opens() {
        let dir = std::env::temp_dir().join(format!("zwork-single-{}", uuid::Uuid::new_v4().simple()));
        let first = claim(&dir, WAIT).ok().expect("nothing else is open");
        let calls = first.calls.clone();
        let window = std::thread::spawn(move || shown(calls.recv_blocking().unwrap()));
        assert_eq!(claim(&dir, WAIT).err(), Some(Open::Shown));
        window.join().unwrap();
        // One that hangs never answers.
        assert_eq!(claim(&dir, Duration::from_millis(300)).err(), Some(Open::Stuck));
        // One that is closing doesn't answer; the next start waits for it.
        let closing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(first);
        });
        assert!(claim(&dir, WAIT).is_ok());
        closing.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
