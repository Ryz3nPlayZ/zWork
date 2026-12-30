//! `deploy_web_app` tool — serve a local web app and return its URL.
//!
//! Inspects the project directory: if it has a `package.json` with a `dev` or
//! `start` script, runs that (npm); otherwise falls back to a static
//! `http.server` over `index.html`. Mirrors the Python `_deploy_web_app`.

use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

/// Find the first free port among the preferred list, else pick any OS-assigned
/// port (0). Returns the bound port.
fn pick_free_port(preferred: &[u16]) -> u16 {
    for &port in preferred {
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    // Fallback: let the OS assign one.
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(0)
}

/// Poll localhost:port until it accepts a connection or the timeout expires.
/// Tries IPv4 and IPv6: dev servers like Vite listen on `localhost`, which
/// Node often resolves to `::1` only (Windows especially). Each try is capped:
/// Windows takes about 2 s to refuse a closed localhost port.
async fn wait_for_port(port: u16, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    // tokio's connect, so the wait never blocks a runtime worker thread.
    let open = |ip: std::net::IpAddr| async move {
        let connect = tokio::net::TcpStream::connect((ip, port));
        matches!(tokio::time::timeout(Duration::from_millis(300), connect).await, Ok(Ok(_)))
    };
    while Instant::now() < deadline {
        if open(std::net::Ipv4Addr::LOCALHOST.into()).await
            || open(std::net::Ipv6Addr::LOCALHOST.into()).await
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    false
}

/// `npm` is a batch file on Windows, and `Command` only finds it by its full name.
fn npm_program(windows: bool) -> &'static str {
    if windows { "npm.cmd" } else { "npm" }
}

fn npm(args: &[&str]) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(npm_program(cfg!(windows)));
    c.args(args);
    c
}

/// zWork's managed Python (or `python` / `python3` from PATH) serving the folder.
fn static_server(port: u16) -> tokio::process::Command {
    let mut c = crate::runtime::python();
    c.args(["-m", "http.server", &port.to_string()]);
    c
}

/// Start a detached server with `PORT` in its environment. No shell: `cmd`
/// on Windows can't read `PORT=… npm …`. The returned child is only for
/// tests; dropping it leaves the server running past the agent turn.
fn run_background(mut cmd: tokio::process::Command, port: u16, cwd: &Path) -> std::io::Result<tokio::process::Child> {
    cmd.env("PORT", port.to_string())
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    unsafe {
        cmd.pre_exec(|| {
            // New session, so the server isn't tied to the backend's process group.
            let _ = nix::unistd::setsid();
            Ok(())
        });
    }
    #[cfg(windows)]
    {
        const DETACHED_PROCESS: u32 = 0x00000008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()
}

/// Expand a leading `~/` to the user's home directory. Returns the input
/// unchanged if there's nothing to expand or the home dir can't be resolved.
fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest).to_string_lossy().to_string();
        }
    }
    path.to_string()
}

/// Deploy a web app from a project directory. Returns a JSON object with
/// `ok` and `message` (the URL on success, an explanation on failure).
pub async fn deploy(project_path: &str, _framework: &str) -> Value {
    // Expand a leading ~/ to the home directory without an extra dependency.
    let expanded = expand_tilde(project_path);
    let p = Path::new(&expanded);
    if !p.exists() {
        return json!({ "ok": false, "message": format!("Project path does not exist: {}", project_path) });
    }
    if !p.is_dir() {
        return json!({ "ok": false, "message": format!("Project path is not a directory: {}", project_path) });
    }

    let pkg = p.join("package.json");
    if pkg.exists() {
        if let Ok(text) = std::fs::read_to_string(&pkg) {
            if let Ok(data) = serde_json::from_str::<Value>(&text) {
                let scripts = data.get("scripts").and_then(|s| s.as_object());
                let has = |key: &str| scripts.map(|s| s.contains_key(key)).unwrap_or(false);
                if has("dev") {
                    let port = pick_free_port(&[5173, 3000, 8080]);
                    if let Err(e) = run_background(npm(&["run", "dev"]), port, p) {
                        return json!({ "ok": false, "message": format!("Couldn't start `npm run dev`: {e}. Is Node.js installed?") });
                    }
                    if wait_for_port(port, Duration::from_secs(8)).await {
                        return json!({
                            "ok": true,
                            "message": format!("Started `npm run dev` in {}. Open http://localhost:{}", p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), port),
                            "url": format!("http://localhost:{}", port),
                        });
                    }
                    return json!({ "ok": false, "message": format!("`npm run dev` started but port {} never opened. The dev server may have crashed — check its output.", port) });
                }
                if has("start") {
                    let port = pick_free_port(&[3000, 8080]);
                    if let Err(e) = run_background(npm(&["start"]), port, p) {
                        return json!({ "ok": false, "message": format!("Couldn't start `npm start`: {e}. Is Node.js installed?") });
                    }
                    if wait_for_port(port, Duration::from_secs(8)).await {
                        return json!({
                            "ok": true,
                            "message": format!("Started `npm start` in {}. Open http://localhost:{}.", p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), port),
                            "url": format!("http://localhost:{}", port),
                        });
                    }
                    return json!({ "ok": false, "message": format!("`npm start` started but port {} never opened. The server may have crashed — check its output.", port) });
                }
            }
        }
    }

    let index = p.join("index.html");
    if index.exists() {
        let port = pick_free_port(&[8000, 8080, 5173]);
        if let Err(e) = run_background(static_server(port), port, p) {
            return json!({ "ok": false, "message": format!("Couldn't start Python's web server: {e}") });
        }
        if wait_for_port(port, Duration::from_secs(5)).await {
            return json!({
                "ok": true,
                "message": format!("Serving {} at http://localhost:{}", p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), port),
                "url": format!("http://localhost:{}", port),
            });
        }
        return json!({ "ok": false, "message": format!("http.server started but port {} never opened. The process may have crashed immediately.", port) });
    }

    json!({ "ok": false, "message": format!("No index.html or package.json in {}. Nothing obvious to serve.", project_path) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn npm_is_the_batch_file_on_windows() {
        assert_eq!(npm_program(true), "npm.cmd");
        assert_eq!(npm_program(false), "npm");
    }

    // A dev server listening on IPv6 localhost only still counts as started.
    #[tokio::test]
    async fn sees_a_server_on_ipv6_localhost() {
        // Skipped on machines without IPv6; GitHub's runners have it.
        let Ok(listener) = std::net::TcpListener::bind(("::1", 0)) else { return };
        let port = listener.local_addr().unwrap().port();
        assert!(wait_for_port(port, Duration::from_secs(2)).await);
    }

    // Runs in the Linux and Windows CI jobs: a folder with an index.html is
    // served without a shell, on the port we chose.
    #[tokio::test]
    async fn serves_a_static_folder() {
        let dir = std::env::temp_dir().join(format!("zwork-deploy-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<h1>hi</h1>").unwrap();
        let port = pick_free_port(&[]);
        let mut child = run_background(static_server(port), port, &dir).expect("python starts");
        let up = wait_for_port(port, Duration::from_secs(15)).await;
        let _ = child.kill().await;
        let _ = std::fs::remove_dir_all(&dir);
        assert!(up, "http.server never opened port {port}");
    }
}
