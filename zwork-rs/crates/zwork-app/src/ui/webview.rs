//! Interactive inline artifact previews via a native child WebView2 window
//! (Windows). HTML/SVG artifacts are laid out as GPUI cards in the chat, and a
//! WebView2 controller is positioned over the preview body so the page is
//! genuinely interactive in place (buttons, inputs, JS, focus, scrolling in the
//! page) instead of being a screenshot.
//!
//! The WebView2 window is clipped to the chat's visible region with
//! `SetWindowRgn`, so it never covers the floating chat header, composer, or
//! overlays while the message scrolls behind them. On non-Windows platforms
//! (and if the WebView2 runtime is unavailable) this is a no-op and the inline
//! card keeps its static preview image with Open / Open-in-browser fallbacks.

#[cfg(not(target_os = "windows"))]
use std::path::PathBuf;

#[cfg(not(target_os = "windows"))]
use crate::app::AppEvent;

#[cfg(not(target_os = "windows"))]
#[derive(Clone)]
pub struct ArtifactWebviews;

#[cfg(not(target_os = "windows"))]
impl ArtifactWebviews {
    pub fn new(_parent_hwnd: Option<isize>, _data_dir: PathBuf, _tx: async_channel::Sender<AppEvent>) -> Self {
        ArtifactWebviews
    }

    /// Advances the frame counter so requests not laid out recently are pruned.
    pub fn begin_frame(&self) {}

    #[allow(clippy::too_many_arguments)]
    pub fn layout(
        &self,
        _key: &str,
        _url: &str,
        _bounds: (i32, i32, i32, i32),
        _clip: (i32, i32, i32, i32),
        _radius_px: i32,
        _dark: bool,
        _bg: (u8, u8, u8),
        _bg_alpha: u8,
        _allow: bool,
    ) {
    }

    /// Sends a JSON message to an embedded page (`window.chrome.webview`).
    /// Returns false when that page isn't mounted yet.
    pub fn post_json(&self, _key: &str, _payload: &str) -> bool {
        false
    }

    /// Content-fit height reported by the embedded page (physical CSS px),
    /// when one is available.
    pub fn measured_height(&self, _key: &str) -> Option<f32> {
        None
    }

    pub fn close_all(&self) {}
}

/// Whether a preview may go to `to`: only the page zWork wrote for it, a file on
/// this computer with that exact name. A page that could leave would carry what
/// it knows along in the address.
#[cfg(any(target_os = "windows", test))]
fn stays_on_page(page: &str, to: &str) -> bool {
    let file = |u: &str| {
        let u = reqwest::Url::parse(u).ok()?;
        (u.scheme() == "file" && u.host_str().unwrap_or("").is_empty()).then(|| u.path().rsplit('/').next().unwrap_or("").to_string())
    };
    file(page).is_some_and(|name| !name.is_empty() && file(to).as_ref() == Some(&name))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_preview_cannot_leave_its_page() {
        let page = "file:///C:/Users/Zoë/AppData/Local/zWork/artifact-previews/live_00ab.html";
        let ok = |to| super::stays_on_page(page, to);
        assert!(ok(page));
        assert!(ok("file:///C:/Users/Zo%C3%AB/AppData/Local/zWork/artifact-previews/live_00ab.html?v=400#top"));
        for bad in [
            "https://evil.example/?d=secret", "http://127.0.0.1:8787/api/chats", "https://evil.example/live_00ab.html",
            "file://evil.example/share/live_00ab.html", "file:///C:/Users/me/taxes.html", "about:blank", "javascript:1", "ms-settings:", "",
        ] {
            assert!(!ok(bad), "{bad}");
        }
        assert!(!super::stays_on_page("", ""));
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;
    use std::rc::Rc;

    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    use webview2_com::{
        CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
        DownloadStartingEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
        PermissionRequestedEventHandler, WebMessageReceivedEventHandler,
    };
    use windows::core::{Interface, BOOL, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, HGDIOBJ, RGN_AND,
    };
    use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW};

    use crate::app::AppEvent;

    /// Injected into every artifact page. Measures the real layout (including
    /// content that overflows a `100vh; overflow:hidden` centered card like a
    /// tall timer) and reports the viewport height the page needs, so the inline
    /// card expands to show the whole page instead of clipping it.
    const MEASURE_JS: &str = r#"
(function () {
  if (window.__zworkMeasureInstalled) return;
  window.__zworkMeasureInstalled = true;

  // ---- zWork theme bridge -------------------------------------------------
  var initialTheme = '__ZWORK_THEME__';
  function applyTheme(theme) {
    theme = theme === 'dark' ? 'dark' : 'light';
    try { document.documentElement.setAttribute('data-zwork-theme', theme); } catch (e) {}
    try { window.dispatchEvent(new CustomEvent('zwork-theme-change', { detail: { theme: theme } })); } catch (e) {}
  }
  window.__zworkApplyTheme = applyTheme;
  try { document.documentElement.setAttribute('data-zwork-theme', initialTheme); } catch (e) {}

  // Base theme tokens (same Parchment values zWork injects into previews).
  // Inserted before the page's own styles so the page can override anything.
  var BASE_CSS = `__ZWORK_THEME_CSS__`;
  function injectBase() {
    try {
      if (document.getElementById('zwork-theme-base')) return;
      var parent = document.head || document.documentElement;
      if (!parent) return;
      var style = document.createElement('style');
      style.id = 'zwork-theme-base';
      style.textContent = BASE_CSS;
      parent.insertBefore(style, parent.firstChild);
    } catch (e) {}
  }
  injectBase();

  // ---- content height measurement ---------------------------------------
  function measure() {
    try {
      if (!document.body) return;
      var body = document.body;
      var cs = getComputedStyle(body);
      var pt = parseFloat(cs.paddingTop) || 0;
      var pb = parseFloat(cs.paddingBottom) || 0;
      var vw = window.innerWidth || document.documentElement.clientWidth || 1;
      var vh = window.innerHeight || document.documentElement.clientHeight || 1;
      var maxB = 0, minT = Infinity;
      var nodes = body.querySelectorAll('*');
      for (var i = 0; i < nodes.length; i++) {
        var el = nodes[i];
        var s = getComputedStyle(el);
        if (s.display === 'none' || s.visibility === 'hidden') continue;
        var r = el.getBoundingClientRect();
        if (r.width < 1 || r.height < 1) continue;
        // Full-bleed backdrops / overlays should not pin or inflate the height.
        if ((s.position === 'fixed' || s.position === 'absolute') && r.width >= vw * 0.9 && r.height >= vh * 0.8) continue;
        if (r.height > 4000) continue;
        if (r.bottom > maxB) maxB = r.bottom;
        if (r.top < minT) minT = r.top;
      }
      if (!isFinite(minT)) { minT = 0; maxB = body.scrollHeight || vh; }
      var needed = Math.ceil(Math.max(body.scrollHeight || 0, (maxB - minT) + pt + pb));
      needed = Math.max(180, Math.min(760, needed));
      if (window.chrome && window.chrome.webview) {
        window.chrome.webview.postMessage(JSON.stringify({ zwork: 'height', height: needed }));
      }
    } catch (e) {}
  }
  window.__zworkMeasure = measure;
  document.addEventListener('DOMContentLoaded', function () { injectBase(); setTimeout(measure, 0); });
  window.addEventListener('load', function () {
    setTimeout(measure, 40);
    setTimeout(measure, 350);
    setTimeout(measure, 900);
  });
  window.addEventListener('resize', function () { setTimeout(measure, 90); });
})();
"#;

    fn parse_height_message(text: &str) -> Option<f32> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        if v.get("zwork").and_then(|x| x.as_str()) != Some("height") {
            return None;
        }
        let h = v.get("height").and_then(|x| x.as_f64())? as f32;
        if !h.is_finite() {
            return None;
        }
        Some(h.clamp(180.0, 760.0))
    }

    #[derive(Clone, Debug)]
    struct WvRequest {
        url: String,
        /// Full element bounds in physical pixels, relative to the GPUI window's client area.
        bounds: (i32, i32, i32, i32),
        /// Already-intersected visible region, physical pixels, relative to the client area.
        clip: (i32, i32, i32, i32),
        /// Corner radius in physical pixels (for the rounded live preview card).
        radius_px: i32,
        /// zWork theme: drives `prefers-color-scheme` + `data-zwork-theme`.
        dark: bool,
        bg: (u8, u8, u8),
        bg_alpha: u8,
        allow: bool,
        last_seen: u64,
    }

    struct Slot {
        controller: ICoreWebView2Controller,
        webview: ICoreWebView2,
        /// The WebView2 child HWND under the GPUI window, used for region clipping.
        hwnd: Option<isize>,
        /// The page on show, also read by the guard that keeps it there.
        url: Rc<RefCell<String>>,
        bounds: Option<(i32, i32, i32, i32)>,
        /// Last applied region: ((left, top, right, bottom) in child coords, radius).
        region: Option<((i32, i32, i32, i32), i32)>,
        bg: Option<(u8, u8, u8, u8)>,
        theme_dark: Option<bool>,
        visible: bool,
        last_seen: u64,
    }

    struct Inner {
        parent_hwnd: Option<isize>,
        data_dir: PathBuf,
        env: Option<ICoreWebView2Environment>,
        env_started: bool,
        env_failed: Option<String>,
        epoch: u64,
        requests: HashMap<String, WvRequest>,
        slots: HashMap<String, Slot>,
        /// Content-fit heights reported by embedded pages (`window.chrome.webview.postMessage`).
        heights: HashMap<String, f32>,
        /// Key whose controller is currently being created (creation is serialized
        /// so the new child HWND can be attributed to the right slot).
        creating: Option<String>,
        known_children: HashSet<isize>,
    }

    #[derive(Clone)]
    pub struct ArtifactWebviews {
        inner: Rc<RefCell<Inner>>,
        tx: async_channel::Sender<AppEvent>,
    }

    impl ArtifactWebviews {
        pub fn new(parent_hwnd: Option<isize>, data_dir: PathBuf, tx: async_channel::Sender<AppEvent>) -> Self {
            ArtifactWebviews {
                inner: Rc::new(RefCell::new(Inner {
                    parent_hwnd,
                    data_dir,
                    env: None,
                    env_started: false,
                    env_failed: None,
                    epoch: 0,
                    requests: HashMap::new(),
                    slots: HashMap::new(),
                    heights: HashMap::new(),
                    creating: None,
                    known_children: HashSet::new(),
                })),
                tx,
            }
        }

        /// Called once per GPUI render. Requests that have not been laid out for
        /// several frames belong to a message that scrolled away or another chat;
        /// close their controllers so background pages do not keep running.
        pub fn begin_frame(&self) {
            let (to_close, stale_env): (Vec<Slot>, bool) = {
                let mut st = self.inner.borrow_mut();
                st.epoch = st.epoch.wrapping_add(1);
                let epoch = st.epoch;
                st.requests.retain(|_, r| epoch.saturating_sub(r.last_seen) <= 4);
                if st.epoch == 1 && st.parent_hwnd.is_none() {
                    st.env_failed = Some("No parent window handle for the embedded preview.".into());
                }
                let live_keys: HashSet<String> = st.requests.keys().cloned().collect();
                st.heights.retain(|k, _| live_keys.contains(k));
                let stale_keys: Vec<String> = st
                    .slots
                    .iter()
                    .filter(|(k, s)| !live_keys.contains(*k) && epoch.saturating_sub(s.last_seen) > 4)
                    .map(|(k, _)| k.clone())
                    .collect();
                let mut closed = Vec::new();
                for key in stale_keys {
                    if let Some(slot) = st.slots.remove(&key) {
                        closed.push(slot);
                    }
                }
                (closed, false)
            };
            let _ = stale_env;
            for slot in to_close {
                let _ = unsafe { slot.controller.SetIsVisible(false) };
                let _ = unsafe { slot.controller.Close() };
            }
        }

        /// Positions (or creates) the WebView2 for one inline artifact preview.
        /// Called from a GPUI canvas paint callback on every frame.
        #[allow(clippy::too_many_arguments)]
        pub fn layout(
            &self,
            key: &str,
            url: &str,
            bounds: (i32, i32, i32, i32),
            clip: (i32, i32, i32, i32),
            radius_px: i32,
            dark: bool,
            bg: (u8, u8, u8),
            bg_alpha: u8,
            allow: bool,
        ) {
            let epoch = {
                let mut st = self.inner.borrow_mut();
                let epoch = st.epoch;
                let req = WvRequest {
                    url: url.to_string(),
                    bounds,
                    clip,
                    radius_px,
                    dark,
                    bg,
                    bg_alpha,
                    allow,
                    last_seen: epoch,
                };
                if let Some(slot) = st.slots.get_mut(key) {
                    slot.last_seen = epoch;
                    apply_request(slot, &req);
                }
                st.requests.insert(key.to_string(), req);
                epoch
            };
            // Start environment / create the controller if needed. Only when
            // this key is currently visible and allowed.
            if allow {
                self.ensure_env_and_queue(Some(epoch));
            }
        }

        /// Sends a JSON message to an embedded page (`window.chrome.webview`).
        /// Returns false when that page isn't mounted/visible yet.
        pub fn post_json(&self, key: &str, payload: &str) -> bool {
            let st = self.inner.borrow();
            let Some(slot) = st.slots.get(key) else { return false };
            if !slot.visible {
                return false;
            }
            let _ = unsafe { slot.webview.PostWebMessageAsJson(&HSTRING::from(payload)) };
            true
        }

        /// Height (in CSS/physical px at 100% zoom) the embedded page needs to
        /// show its whole layout without clipping, once it has reported one.
        pub fn measured_height(&self, key: &str) -> Option<f32> {
            self.inner.borrow().heights.get(key).copied()
        }

        pub fn close_all(&self) {
            let slots: Vec<Slot> = {
                let mut st = self.inner.borrow_mut();
                st.requests.clear();
                st.heights.clear();
                st.slots.drain().map(|(_, s)| s).collect()
            };
            for slot in slots {
                let _ = unsafe { slot.controller.SetIsVisible(false) };
                let _ = unsafe { slot.controller.Close() };
            }
        }

        fn ensure_env_and_queue(&self, current_epoch: Option<u64>) {
            let need_env = {
                let mut st = self.inner.borrow_mut();
                if st.env_failed.is_some() {
                    return;
                }
                if st.env.is_some() {
                    false
                } else if !st.env_started {
                    st.env_started = true;
                    true
                } else {
                    false
                }
            };
            if need_env {
                self.start_env_creation();
                return;
            }
            self.process_queue(current_epoch);
        }

        fn start_env_creation(&self) {
            let Some(parent) = self.inner.borrow().parent_hwnd else {
                self.inner.borrow_mut().env_failed = Some("No parent window handle for the embedded preview.".into());
                return;
            };
            let _ = parent;
            let data_dir = self.inner.borrow().data_dir.clone();
            if let Err(e) = std::fs::create_dir_all(&data_dir) {
                self.inner.borrow_mut().env_failed = Some(format!("Couldn't create the embedded preview folder: {e}"));
                return;
            }
            // WebView2 wants an absolute path for the user data folder.
            let data_dir = std::fs::canonicalize(&data_dir).unwrap_or(data_dir);
            let user_data = HSTRING::from(data_dir.as_os_str());
            let inner = self.inner.clone();
            let tx = self.tx.clone();
            let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
                match (result, env) {
                    (Ok(()), Some(env)) => {
                        inner.borrow_mut().env = Some(env);
                    }
                    (Err(e), _) => {
                        inner.borrow_mut().env_failed = Some(format!("Embedded WebView2 runtime unavailable: {e}"));
                    }
                    _ => {
                        inner.borrow_mut().env_failed = Some("Embedded WebView2 runtime returned no environment.".into());
                    }
                }
                let _ = tx.try_send(AppEvent::ArtifactsChanged);
                // The ready handler will be driven by the next paint (or this
                // notification's render); try once here as well.
                let this = ArtifactWebviews { inner: inner.clone(), tx: tx.clone() };
                this.process_queue(None);
                Ok(())
            }));
            let create = unsafe {
                CreateCoreWebView2EnvironmentWithOptions(
                    PCWSTR::null(),
                    &user_data,
                    None::<&ICoreWebView2EnvironmentOptions>,
                    &handler,
                )
            };
            if let Err(e) = create {
                self.inner.borrow_mut().env_failed = Some(format!("Couldn't start embedded WebView2: {e}"));
            }
        }

        fn process_queue(&self, current_epoch: Option<u64>) {
            let (env, parent, key) = {
                let mut st = self.inner.borrow_mut();
                let Some(env) = st.env.clone() else { return };
                if st.creating.is_some() {
                    return;
                }
                let Some(parent) = st.parent_hwnd else { return };
                let epoch = current_epoch.unwrap_or(st.epoch);
                // Skip requests that are not visible; prefer the most recently seen.
                let mut candidates: Vec<(&String, &WvRequest)> = st
                    .requests
                    .iter()
                    .filter(|(k, r)| {
                        r.allow
                            && r.last_seen == epoch
                            && r.clip.2 > r.clip.0
                            && r.clip.3 > r.clip.1
                            && !st.slots.contains_key(*k)
                    })
                    .collect();
                candidates.sort_by_key(|(_, r)| std::cmp::Reverse(r.last_seen));
                let Some((key, _)) = candidates.first() else { return };
                let key = (*key).clone();
                st.creating = Some(key.clone());
                (env, parent, key)
            };
            let before = enum_children(parent);
            let inner = self.inner.clone();
            let tx = self.tx.clone();
            let parent_hwnd = parent;
            let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
                let mut created_slot: Option<(String, Slot)> = None;
                {
                    let mut st = inner.borrow_mut();
                    let key = st.creating.take().unwrap_or(key);
                    match (result, controller) {
                        (Ok(()), Some(controller)) => {
                            let after = enum_children(parent_hwnd);
                            let new_children: Vec<isize> = after
                                .into_iter()
                                .filter(|h| !before.contains(h) && !st.known_children.contains(h))
                                .collect();
                            let hwnd = new_children
                                .iter()
                                .copied()
                                .find(|h| class_contains_chrome(*h))
                                .or_else(|| (new_children.len() == 1).then_some(new_children[0]));
                            if let Some(h) = hwnd {
                                st.known_children.insert(h);
                            }
                            let initial_dark = st.requests.get(&key).map(|r| r.dark).unwrap_or(true);
                            let configured = configure_controller(&controller, initial_dark);
                            let page = Rc::new(RefCell::new(String::new()));
                            // A preview that can't be kept in place isn't shown at all.
                            let configured = configured.and_then(|w| keep_in_place(&w, page.clone()).map(|()| w));
                            match configured {
                                Ok(webview) => {
                                    // Theme bridge + content-fit measuring script + message bridge.
                                    let script = MEASURE_JS
                                        .replace("__ZWORK_THEME__", if initial_dark { "dark" } else { "light" })
                                        .replace("__ZWORK_THEME_CSS__", crate::ui::artifact::ARTIFACT_THEME_CSS);
                                    let _ = unsafe {
                                        webview.AddScriptToExecuteOnDocumentCreated(
                                            &HSTRING::from(script),
                                            None::<&ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler>,
                                        )
                                    };
                                    let mut msg_token = 0;
                                    let inner_msg = inner.clone();
                                    let tx_msg = tx.clone();
                                    let key_msg = key.clone();
                                    let msg_handler = WebMessageReceivedEventHandler::create(Box::new(move |_w, args| {
                                        if let Some(args) = args {
                                            let mut raw = PWSTR::null();
                                            if unsafe { args.TryGetWebMessageAsString(&mut raw) }.is_ok() {
                                                let text = CoTaskMemPWSTR::from(raw).to_string();
                                                if let Some(h) = parse_height_message(&text) {
                                                    let changed = {
                                                        let mut st = inner_msg.borrow_mut();
                                                        let prev = st.heights.get(&key_msg).copied();
                                                        if prev.is_none_or(|p| (p - h).abs() > 3.0) {
                                                            st.heights.insert(key_msg.clone(), h);
                                                            true
                                                        } else {
                                                            false
                                                        }
                                                    };
                                                    if changed {
                                                        let _ = tx_msg.try_send(AppEvent::ArtifactsChanged);
                                                    }
                                                } else if text.contains("\"mote_visi_ready\"") {
                                                    // The mote face page mounted and is listening for
                                                    // state messages: repaint so the app can send it.
                                                    let _ = tx_msg.try_send(AppEvent::ArtifactsChanged);
                                                }
                                            }
                                        }
                                        Ok(())
                                    }));
                                    let _ = unsafe { webview.add_WebMessageReceived(&msg_handler, &mut msg_token) };
                                    st.heights.remove(&key);
                                    let mut slot = Slot {
                                        controller,
                                        webview,
                                        hwnd,
                                        url: page,
                                        bounds: None,
                                        region: None,
                                        bg: None,
                                        theme_dark: Some(initial_dark),
                                        visible: false,
                                        last_seen: st.epoch,
                                    };
                                    if let Some(req) = st.requests.get(&key).cloned() {
                                        apply_request(&mut slot, &req);
                                    }
                                    created_slot = Some((key, slot));
                                }
                                Err(e) => {
                                    st.env_failed = Some(format!("Couldn't configure embedded WebView2: {e}"));
                                }
                            }
                        }
                        (Err(e), _) => {
                            // One failed controller shouldn't disable all others; remember the error.
                            st.env_failed = Some(format!("Couldn't create embedded WebView2: {e}"));
                        }
                        _ => {}
                    }
                }
                if let Some((key, slot)) = created_slot {
                    inner.borrow_mut().slots.insert(key, slot);
                }
                let _ = tx.try_send(AppEvent::ArtifactsChanged);
                let this = ArtifactWebviews { inner: inner.clone(), tx: tx.clone() };
                this.process_queue(None);
                Ok(())
            }));
            let parent_hwnd = HWND(parent as *mut core::ffi::c_void);
            let create = unsafe { env.CreateCoreWebView2Controller(parent_hwnd, &handler) };
            if let Err(e) = create {
                let mut st = self.inner.borrow_mut();
                st.creating = None;
                st.env_failed = Some(format!("Couldn't start embedded WebView2 controller: {e}"));
            }
        }
    }

    fn set_webview_theme(webview: &ICoreWebView2, dark: bool) {
        if let Ok(w13) = webview.cast::<ICoreWebView2_13>() {
            if let Ok(profile) = unsafe { w13.Profile() } {
                let _ = unsafe {
                    profile.SetPreferredColorScheme(if dark {
                        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
                    } else {
                        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
                    })
                };
            }
        }
    }

    fn configure_controller(controller: &ICoreWebView2Controller, dark: bool) -> windows::core::Result<ICoreWebView2> {
        let webview = unsafe { controller.CoreWebView2()? };
        set_webview_theme(&webview, dark);
        if let Ok(settings) = unsafe { webview.Settings() } {
            let _ = unsafe { settings.SetAreDefaultContextMenusEnabled(false) };
            let _ = unsafe { settings.SetAreDevToolsEnabled(cfg!(debug_assertions)) };
            let _ = unsafe { settings.SetIsStatusBarEnabled(false) };
            let _ = unsafe { settings.SetAreDefaultScriptDialogsEnabled(false) };
            let _ = unsafe { settings.SetIsZoomControlEnabled(false) };
            if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
                let _ = unsafe { settings3.SetAreBrowserAcceleratorKeysEnabled(false) };
            }
        }
        let _ = unsafe { controller.SetIsVisible(false) };
        Ok(webview)
    }

    /// A preview never leaves its page, opens a window, saves a file or uses the camera.
    fn keep_in_place(webview: &ICoreWebView2, page: Rc<RefCell<String>>) -> windows::core::Result<()> {
        let mut token = 0;
        let stay = NavigationStartingEventHandler::create(Box::new(move |_w, args| {
            if let Some(args) = args {
                let mut raw = PWSTR::null();
                unsafe { args.Uri(&mut raw)? };
                let to = CoTaskMemPWSTR::from(raw).to_string();
                if !super::stays_on_page(&page.borrow(), &to) {
                    unsafe { args.SetCancel(true)? };
                }
            }
            Ok(())
        }));
        unsafe { webview.add_NavigationStarting(&stay, &mut token)? };
        let no_window = NewWindowRequestedEventHandler::create(Box::new(|_w, args| {
            args.map_or(Ok(()), |a| unsafe { a.SetHandled(true) })
        }));
        unsafe { webview.add_NewWindowRequested(&no_window, &mut token)? };
        let deny = PermissionRequestedEventHandler::create(Box::new(|_w, args| {
            args.map_or(Ok(()), |a| unsafe { a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY) })
        }));
        unsafe { webview.add_PermissionRequested(&deny, &mut token)? };
        let no_download = DownloadStartingEventHandler::create(Box::new(|_w, args| {
            args.map_or(Ok(()), |a| unsafe { a.SetCancel(true) })
        }));
        unsafe { webview.cast::<ICoreWebView2_4>()?.add_DownloadStarting(&no_download, &mut token) }
    }

    fn apply_request(slot: &mut Slot, req: &WvRequest) {
        let visible_area = req.allow && req.clip.2 > req.clip.0 && req.clip.3 > req.clip.1;
        if !visible_area {
            if slot.visible {
                let _ = unsafe { slot.controller.SetIsVisible(false) };
                slot.visible = false;
            }
            return;
        }
        if *slot.url.borrow() != req.url {
            *slot.url.borrow_mut() = req.url.clone();
            let _ = unsafe { slot.webview.Navigate(&HSTRING::from(req.url.as_str())) };
        }
        let b = req.bounds;
        if slot.bounds != Some(b) {
            let _ = unsafe {
                slot.controller.SetBounds(RECT {
                    left: b.0,
                    top: b.1,
                    right: b.2,
                    bottom: b.3,
                })
            };
            slot.bounds = Some(b);
        }
        let want_bg = (req.bg.0, req.bg.1, req.bg.2, req.bg_alpha);
        if slot.bg != Some(want_bg) {
            if let Ok(c2) = slot.controller.cast::<ICoreWebView2Controller2>() {
                let _ = unsafe {
                    c2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                        A: req.bg_alpha,
                        R: req.bg.0,
                        G: req.bg.1,
                        B: req.bg.2,
                    })
                };
            }
            slot.bg = Some(want_bg);
        }
        // Live theme switch: update `prefers-color-scheme` / `light-dark()` via
        // the WebView2 profile and notify page scripts via `data-zwork-theme`.
        if slot.theme_dark != Some(req.dark) {
            set_webview_theme(&slot.webview, req.dark);
            let js = format!(
                "window.__zworkApplyTheme && window.__zworkApplyTheme('{}');",
                if req.dark { "dark" } else { "light" }
            );
            let _ = unsafe {
                slot.webview
                    .ExecuteScript(&HSTRING::from(js), None::<&ICoreWebView2ExecuteScriptCompletedHandler>)
            };
            slot.theme_dark = Some(req.dark);
        }

        // Region = rounded card shape ∩ visible chat band. Rounding the native
        // window lets the inline page itself look like a rounded card (no
        // header chrome needed) while still clipping cleanly under the chat
        // header and composer as the thread scrolls.
        let w = b.2 - b.0;
        let h = b.3 - b.1;
        if w <= 0 || h <= 0 {
            return;
        }
        let rel = (
            (req.clip.0 - b.0).max(0),
            (req.clip.1 - b.1).max(0),
            (req.clip.2 - b.0).min(w),
            (req.clip.3 - b.1).min(h),
        );
        if rel.2 <= rel.0 || rel.3 <= rel.1 {
            if slot.visible {
                let _ = unsafe { slot.controller.SetIsVisible(false) };
                slot.visible = false;
            }
            return;
        }
        let radius = req.radius_px.max(0).min(w / 2).min(h / 2);
        let want_region = (rel, radius);
        if slot.region != Some(want_region) {
            let Some(hw) = slot.hwnd else {
                // Without the child HWND we cannot clip/round the native window;
                // keep the static preview instead of covering chat chrome.
                if slot.visible {
                    let _ = unsafe { slot.controller.SetIsVisible(false) };
                    slot.visible = false;
                }
                return;
            };
            let full = rel.0 == 0 && rel.1 == 0 && rel.2 == w && rel.3 == h;
            let applied = unsafe {
                let round = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius * 2, radius * 2);
                if round.0.is_null() {
                    false
                } else if full {
                    if SetWindowRgn(HWND(hw as *mut core::ffi::c_void), Some(round), true) == 0 {
                        let _ = DeleteObject(HGDIOBJ(round.0));
                        false
                    } else {
                        true
                    }
                } else {
                    let clip_r = CreateRectRgn(rel.0, rel.1, rel.2, rel.3);
                    let dest = CreateRectRgn(0, 0, 0, 0);
                    if clip_r.0.is_null() || dest.0.is_null() {
                        if !clip_r.0.is_null() {
                            let _ = DeleteObject(HGDIOBJ(clip_r.0));
                        }
                        if !dest.0.is_null() {
                            let _ = DeleteObject(HGDIOBJ(dest.0));
                        }
                        let _ = DeleteObject(HGDIOBJ(round.0));
                        false
                    } else {
                        let _ = CombineRgn(Some(dest), Some(round), Some(clip_r), RGN_AND);
                        let _ = DeleteObject(HGDIOBJ(round.0));
                        let _ = DeleteObject(HGDIOBJ(clip_r.0));
                        if SetWindowRgn(HWND(hw as *mut core::ffi::c_void), Some(dest), true) == 0 {
                            let _ = DeleteObject(HGDIOBJ(dest.0));
                            false
                        } else {
                            true
                        }
                    }
                }
            };
            if applied {
                slot.region = Some(want_region);
            }
        }

        if !slot.visible {
            let _ = unsafe { slot.controller.SetIsVisible(true) };
            slot.visible = true;
        }
    }

    fn enum_children(parent: isize) -> Vec<isize> {
        unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let list = &mut *(lparam.0 as *mut Vec<isize>);
            list.push(hwnd.0 as isize);
            BOOL(1)
        }
        let mut out: Vec<isize> = Vec::new();
        unsafe {
            let _ = EnumChildWindows(
                Some(HWND(parent as *mut core::ffi::c_void)),
                Some(collect),
                LPARAM(&mut out as *mut Vec<isize> as isize),
            );
        }
        out
    }

    fn class_contains_chrome(hwnd: isize) -> bool {
        let mut buf = [0u16; 256];
        let len = unsafe { GetClassNameW(HWND(hwnd as *mut core::ffi::c_void), &mut buf) };
        if len <= 0 {
            return false;
        }
        let name = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
        name.contains("chrome_widgetwin") || name.contains("webview2") || name.contains("chrome_child")
    }
}

#[cfg(target_os = "windows")]
pub use imp::ArtifactWebviews;
