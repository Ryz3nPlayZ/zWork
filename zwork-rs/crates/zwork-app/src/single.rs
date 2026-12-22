//! One zWork per data folder: opening it again brings the running one forward
//! instead of starting a second one on the same chats.

use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;

/// Longer than the running app may take to save and close.
const WAIT: Duration = Duration::from_secs(6);

/// Held for as long as the app runs. The system lets go of the lock however it ends.
pub struct Single {
    _lock: Option<File>,
    /// Each one is another start asking for the window; `shown` answers it.
    pub calls: async_channel::Receiver<TcpStream>,
}

/// None when zWork is already open on this folder; its window is in front now.
pub fn claim(dir: &Path) -> Option<Single> {
    let _ = std::fs::create_dir_all(dir);
    let port_file = dir.join("app.port");
    let lock = match File::create(dir.join("app.lock")) {
        Ok(file) => {
            let give_up = std::time::Instant::now() + WAIT;
            loop {
                match file.try_lock() {
                    Ok(()) => break Some(file),
                    Err(TryLockError::WouldBlock) => {
                        // No answer: that one is closing, so its lock is free in a moment.
                        if show_running(&port_file) || std::time::Instant::now() > give_up {
                            return None;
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
    Some(Single { _lock: lock, calls })
}

/// Tells the other start that the window is in front.
pub fn shown(mut call: TcpStream) {
    let _ = call.write_all(b"1");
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
        let first = claim(&dir).expect("nothing else is open");
        let calls = first.calls.clone();
        let window = std::thread::spawn(move || shown(calls.recv_blocking().unwrap()));
        assert!(claim(&dir).is_none());
        window.join().unwrap();
        // One that is closing doesn't answer; the next start waits for it.
        let closing = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            drop(first);
        });
        assert!(claim(&dir).is_some());
        closing.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
