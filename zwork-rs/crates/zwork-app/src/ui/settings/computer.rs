//! Settings -> Computer access: what zWork may do on this computer.
//! Mirrors `ComputerPanel` in the React Settings: the two macOS permissions
//! desktop control needs (a Mac only), the Chrome extension pairing, and the
//! "skip the check before risky actions" switch.
//!
//! State lives here (not on `Root`): the page polls while it is open, like the
//! React one, and stops when you leave it.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::Value;

use super::*;
use crate::runtime::runtime;

pub(crate) const HELPER_NAME: &str = "zWork Desktop Control";

// ---------------------------------------------------------------------------
// Pure logic (unit tested)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Step {
    Accessibility,
    ScreenRecording,
}

pub(crate) const STEPS: [Step; 2] = [Step::Accessibility, Step::ScreenRecording];

impl Step {
    fn label(self) -> &'static str {
        match self {
            Step::Accessibility => "Control your apps",
            Step::ScreenRecording => "See your screen",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Step::Accessibility => "Lets zWork click, type and read what's in a window.",
            Step::ScreenRecording => "Lets zWork look at a window when it can't read it.",
        }
    }
    /// The System Settings page for this permission (macOS).
    pub(crate) fn pane_url(self) -> &'static str {
        match self {
            Step::Accessibility => "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
            Step::ScreenRecording => "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture",
        }
    }
}

/// `GET /api/desktop/status`, read the way the React page reads it.
#[derive(Clone, Default, Debug, PartialEq)]
pub(crate) struct Desktop {
    pub driver_ok: bool,
    pub accessibility: bool,
    pub screen_recording: bool,
    pub error: bool,
    pub old_driver: bool,
}

impl Desktop {
    pub(crate) fn from_json(v: &Value) -> Self {
        let b = |k: &str| v.get(k).and_then(Value::as_bool).unwrap_or(false);
        Desktop {
            driver_ok: b("driver_ok"),
            accessibility: b("accessibility"),
            screen_recording: b("screen_recording"),
            error: v.get("error").and_then(Value::as_str).is_some_and(|e| !e.is_empty()),
            old_driver: b("old_driver"),
        }
    }
    fn on(&self, s: Step) -> bool {
        match s {
            Step::Accessibility => self.accessibility,
            Step::ScreenRecording => self.screen_recording,
        }
    }
    pub(crate) fn ready(&self) -> bool {
        self.driver_ok && self.accessibility && self.screen_recording
    }
    /// The first permission still off: the one to turn on now.
    pub(crate) fn next(&self) -> Option<Step> {
        STEPS.into_iter().find(|s| !self.on(*s))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StepBadge {
    On,
    Off,
    CouldntCheck,
    Waiting,
}

impl StepBadge {
    fn text(self) -> &'static str {
        match self {
            StepBadge::On => "On",
            StepBadge::Off => "Off",
            StepBadge::CouldntCheck => "Couldn't check",
            StepBadge::Waiting => "Waiting for you",
        }
    }
}

/// `asked` = zWork already showed the macOS prompt for this step.
pub(crate) fn step_badge(d: &Desktop, step: Step, asked: bool) -> StepBadge {
    if d.on(step) {
        StepBadge::On
    } else if d.error {
        StepBadge::CouldntCheck
    } else if asked && d.next() == Some(step) {
        StepBadge::Waiting
    } else {
        StepBadge::Off
    }
}

/// The Chrome extension pill, or None while the first check is pending.
pub(crate) fn extension_badge(bridge: Option<&Value>) -> Option<(&'static str, Tone)> {
    let v = bridge?;
    let connected = v.get("connected").and_then(Value::as_bool).unwrap_or(false);
    let outdated = v.get("outdated").and_then(Value::as_bool).unwrap_or(false);
    let updating = v.get("update").and_then(Value::as_str) == Some("updating");
    Some(if connected && !outdated {
        ("Connected", Tone::Success)
    } else if updating {
        ("Updating", Tone::Neutral)
    } else if connected && outdated {
        ("Needs an update", Tone::Neutral)
    } else {
        ("Not connected", Tone::Neutral)
    })
}

/// The pairing code as shown: "123 456".
pub(crate) fn spaced_code(code: &str) -> String {
    if code.len() == 6 && code.chars().all(|c| c.is_ascii_digit()) {
        format!("{} {}", &code[..3], &code[3..])
    } else {
        code.to_string()
    }
}

// ---------------------------------------------------------------------------
// Page state
// ---------------------------------------------------------------------------

#[derive(Default)]
struct State {
    desktop: Option<Desktop>,
    bridge: Option<Value>,
    /// Steps zWork already asked macOS about; from then on the button opens System Settings.
    asked: Vec<Step>,
    busy: Option<Step>,
    pair: Option<Pair>,
    pair_busy: bool,
    pair_error: Option<String>,
    dirty: bool,
}

struct Pair {
    code: String,
    dir: Option<String>,
    expires: std::time::Instant,
}

static STATE: Mutex<State> = Mutex::new(State {
    desktop: None,
    bridge: None,
    asked: Vec::new(),
    busy: None,
    pair: None,
    pair_busy: false,
    pair_error: None,
    dirty: false,
});

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let r = f(&mut g);
    g.dirty = true;
    r
}

fn fetch(api: crate::api::Api) {
    runtime().spawn(async move {
        let desktop = if cfg!(target_os = "macos") {
            api.get("/api/desktop/status").await.ok().map(|v| Desktop::from_json(&v))
        } else {
            None
        };
        let bridge = api.get("/api/browser-bridge/status").await.ok();
        with(|s| {
            if desktop.is_some() {
                s.desktop = desktop;
            }
            if bridge.is_some() {
                s.bridge = bridge;
            }
            if s.pair.as_ref().is_some_and(|p| p.expires <= std::time::Instant::now()) {
                s.pair = None;
            }
        });
    });
}

fn reveal_folder(dir: &str) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("explorer").arg(dir).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(dir).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
}

impl Root {
    /// Start reading the status every 2 s while this page is open.
    pub(crate) fn computer_open(&mut self, cx: &mut Context<Self>) {
        fetch(self.api.clone());
        if self.computer_poll.is_some() {
            return;
        }
        self.computer_poll = Some(cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let mut tick = 0u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                tick += 1;
                let alive = this
                    .update(cx, |root, cx| {
                        if root.view != View::Settings || root.settings_tab != SettingsTab::Computer {
                            root.computer_poll = None;
                            return false;
                        }
                        if tick % 4 == 0 {
                            fetch(root.api.clone());
                        }
                        let dirty = std::mem::take(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()).dirty);
                        if dirty {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    fn computer_turn_on(&mut self, step: Step) {
        let asked = with(|s| s.asked.contains(&step));
        if asked {
            let _ = open_url(step.pane_url());
            return;
        }
        with(|s| s.busy = Some(step));
        let api = self.api.clone();
        runtime().spawn(async move {
            let r = api.post("/api/desktop/permissions/grant", serde_json::json!({})).await.ok();
            with(|s| {
                if let Some(v) = r {
                    s.desktop = Some(Desktop::from_json(&v));
                }
                if !s.asked.contains(&step) {
                    s.asked.push(step);
                }
                s.busy = None;
            });
        });
    }

    fn computer_show_code(&mut self) {
        with(|s| {
            s.pair_busy = true;
            s.pair_error = None;
        });
        let api = self.api.clone();
        runtime().spawn(async move {
            let r = api.get("/api/extension/pair-code").await;
            with(|s| {
                s.pair_busy = false;
                match r {
                    Ok(v) => {
                        let secs = v.get("expires_in").and_then(Value::as_u64).unwrap_or(600);
                        s.pair = Some(Pair {
                            code: v.get("code").and_then(Value::as_str).unwrap_or("").to_string(),
                            dir: v.get("extension_dir").and_then(Value::as_str).map(str::to_string),
                            expires: std::time::Instant::now() + Duration::from_secs(secs),
                        });
                    }
                    Err(_) => s.pair_error = Some("Couldn't make a code. Try again.".into()),
                }
            });
        });
    }

    fn computer_show_folder(&mut self) {
        let api = self.api.clone();
        runtime().spawn(async move {
            if let Ok(v) = api.get("/api/extension/folder").await {
                if let Some(d) = v.get("extension_dir").and_then(Value::as_str) {
                    reveal_folder(d);
                }
            }
        });
    }

    pub(super) fn settings_computer(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (desktop, bridge, asked, busy, pair, pair_busy, pair_error) = {
            let g = STATE.lock().unwrap_or_else(|e| e.into_inner());
            (
                g.desktop.clone(),
                g.bridge.clone(),
                g.asked.clone(),
                g.busy,
                g.pair.as_ref().map(|x| (x.code.clone(), x.dir.clone())),
                g.pair_busy,
                g.pair_error.clone(),
            )
        };
        let mut col = div().flex().flex_col().gap(px(28.)).w_full().child(panel_header(
            &p,
            "Computer access",
            "What zWork may do on this computer, and when it stops to ask you first.",
        ));

        // Only macOS asks for permissions; Windows and Linux need none.
        if cfg!(target_os = "macos") {
            col = col.child(self.desktop_control_group(desktop.as_ref(), &asked, busy, cx));
        }

        // Your browser
        let connected = bridge.as_ref().and_then(|v| v.get("connected").and_then(Value::as_bool)).unwrap_or(false);
        let outdated = bridge.as_ref().and_then(|v| v.get("outdated").and_then(Value::as_bool)).unwrap_or(false);
        let update = bridge.as_ref().and_then(|v| v.get("update").and_then(Value::as_str)).map(str::to_string);
        let updating = update.as_deref() == Some("updating");
        let current = connected && !outdated;
        let needs_hand = connected && outdated && !updating;
        let hint = if current {
            "zWork can work in your Chrome, where you're already signed in."
        } else if updating {
            "zWork is updating its Chrome extension. This takes a few seconds."
        } else if needs_hand {
            if update.as_deref() == Some("other_copy") {
                "Chrome loads zWork from a different folder than the one zWork keeps up to date, so it can't update itself."
            } else {
                "This copy of the extension is too old to update itself, so it needs one update by hand."
            }
        } else {
            "Optional. Lets zWork work in your own Chrome, where you're already signed in, and puts a zWork chat next to any page. Without it, zWork uses its own browser."
        };
        let pill = extension_badge(bridge.as_ref()).map(|(t, tone)| badge(&p, t, tone));
        let mut control = div().flex().flex_row().items_center().gap(px(8.));
        if let Some(b) = pill {
            control = control.child(b);
        }
        if bridge.is_some() && !connected && !updating && pair.is_none() {
            control = control.child(widgets::button(
                "computer_connect_chrome",
                "Connect Chrome",
                BtnKind::Secondary,
                &p,
                pair_busy,
                cx,
                |this, _w, cx| {
                    this.computer_show_code();
                    cx.notify();
                },
            ));
        }
        let mut browser = settings_card(&p).child(self.setting_row("Chrome extension", hint, control.into_any_element()));
        if needs_hand {
            let steps = if update.as_deref() == Some("other_copy") {
                "In Chrome, go to chrome://extensions and click Remove on zWork. Then drag this folder onto that page and connect again here. Updates are automatic after that."
            } else {
                "In Chrome, go to chrome://extensions and click the reload arrow on zWork. This page notices by itself, and later updates are automatic."
            };
            let mut b = div().flex().flex_col().gap(px(8.)).w_full().pb(px(14.)).child(
                div().text_size(px(12.)).line_height(px(18.)).text_color(p.ink_soft).child(steps),
            );
            if update.as_deref() == Some("other_copy") {
                b = b.child(div().flex().child(widgets::button(
                    "computer_show_folder_update",
                    "Show the folder",
                    BtnKind::Secondary,
                    &p,
                    false,
                    cx,
                    |this, _w, _cx| this.computer_show_folder(),
                )));
            }
            browser = browser.child(divider(&p)).child(b);
        }
        if let Some(e) = pair_error {
            browser = browser.child(div().py(px(12.)).text_size(px(11.5)).text_color(p.error).child(e));
        }
        if let (Some((code, dir)), false) = (pair, connected) {
            let mut b = div().flex().flex_col().gap(px(10.)).w_full().py(px(14.)).child(
                div()
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .text_color(p.ink_muted)
                    .child("1. In Chrome, go to chrome://extensions and turn on Developer mode (top right). Then drag the zWork extension folder onto that page."),
            );
            if dir.is_some() {
                b = b.child(div().flex().child(widgets::button(
                    "computer_show_folder",
                    "Show the folder",
                    BtnKind::Secondary,
                    &p,
                    false,
                    cx,
                    |this, _w, _cx| this.computer_show_folder(),
                )));
            }
            b = b
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(19.))
                        .text_color(p.ink_muted)
                        .child("2. Click the zWork button in Chrome's toolbar and type this code:"),
                )
                .child(
                    div()
                        .text_size(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child(spaced_code(&code)),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.ink_muted)
                        .child("The code works for 10 minutes. When Chrome connects, this turns to Connected."),
                );
            browser = browser.child(divider(&p)).child(b);
        }
        col = col.child(group(&p, "Your browser", None, browser));

        // Safety
        let safety = settings_card(&p).child(self.pref_toggle_row(
            "computer_skip_check",
            "Skip the check before risky actions",
            "zWork normally stops and asks before anything that can't be undone, like deleting a folder or wiping a disk. Turn this on only if you want it to go ahead without asking. Keep it off unless you're sure.",
            "auto_approve_destructive",
            self.prefs.auto_approve_destructive,
            cx,
        ));
        col.child(group(&p, "Safety", None, safety)).into_any_element()
    }

    fn desktop_control_group(&self, d: Option<&Desktop>, asked: &[Step], busy: Option<Step>, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let ready = d.is_some_and(Desktop::ready);
        let hint = if ready {
            None
        } else {
            Some(format!(
                "To work in your other apps, zWork needs your OK in macOS once. System Settings lists it as {HELPER_NAME}."
            ))
        };
        let mut card = settings_card(&p);
        match d {
            None => {
                card = card.child(div().py(px(14.)).text_size(px(12.)).text_color(p.ink_muted).child("Checking…"));
            }
            Some(d) if !d.driver_ok && !d.error => {
                card = card.child(
                    div().py(px(14.)).text_size(px(12.)).line_height(px(19.)).text_color(p.ink_muted).child(
                        "Desktop control isn't included in this copy of zWork. Everything else works without it; reinstalling zWork adds it back.",
                    ),
                );
            }
            Some(d) if ready => {
                card = card.child(self.setting_row(
                    "Desktop control is on",
                    "zWork can use your apps and see your screen when a task needs it.",
                    badge(&p, "On", Tone::Success),
                ));
            }
            Some(d) => {
                let next = d.next();
                if d.old_driver && next.is_some() {
                    card = card.child(div().pt(px(14.)).text_size(px(12.)).line_height(px(18.)).text_color(p.ink_muted).child(format!(
                        "zWork now has its own helper, {HELPER_NAME}, so macOS asks one more time, even if you allowed CuaDriver before."
                    )));
                }
                for (i, step) in STEPS.into_iter().enumerate() {
                    if i > 0 || (d.old_driver && next.is_some()) {
                        card = card.child(divider(&p));
                    }
                    let was_asked = asked.contains(&step);
                    let b = step_badge(d, step, was_asked);
                    let current = next == Some(step);
                    let hint = if b == StepBadge::Waiting {
                        format!("In System Settings, switch on {HELPER_NAME}, not an older \"CuaDriver\" entry. zWork notices by itself.")
                    } else {
                        step.hint().to_string()
                    };
                    let tone = if b == StepBadge::On { Tone::Success } else { Tone::Neutral };
                    let mut right = div().flex().flex_row().items_center().gap(px(8.)).child(badge(&p, b.text(), tone));
                    if current && b != StepBadge::On {
                        let label = if busy == Some(step) {
                            "Asking…"
                        } else if was_asked {
                            "Open System Settings"
                        } else {
                            "Turn on"
                        };
                        let id: &'static str = match step {
                            Step::Accessibility => "computer_step_accessibility",
                            Step::ScreenRecording => "computer_step_screen",
                        };
                        right = right.child(widgets::button(id, label, BtnKind::Primary, &p, busy.is_some(), cx, move |this, _w, cx| {
                            this.computer_turn_on(step);
                            cx.notify();
                        }));
                    } else if !current && b != StepBadge::On {
                        right = right.child(div().text_size(px(12.)).text_color(p.ink_muted).child(format!("After step {i}")));
                    }
                    card = card.child(self.setting_row(&format!("{}. {}", i + 1, step.label()), &hint, right.into_any_element()));
                }
            }
        }
        if d.is_some_and(|d| d.driver_ok && d.old_driver) {
            card = card.child(div().pb(px(14.)).text_size(px(11.5)).line_height(px(17.)).text_color(p.ink_muted).child(
                "If System Settings also lists \"CuaDriver\", it's left over from an earlier zWork and does nothing now. Select it and click the minus button to remove it.",
            ));
        }
        group(&p, "Desktop control", hint.as_deref(), card)
    }
}

#[cfg(test)]
mod tests {
    use super::{extension_badge, spaced_code, step_badge, Desktop, Step, StepBadge};
    use serde_json::{json, Value};

    #[test]
    fn next_step_is_first_missing() {
        let d = Desktop::from_json(&json!({"driver_ok": true, "accessibility": false, "screen_recording": false}));
        assert_eq!(d.next(), Some(Step::Accessibility));
        let d = Desktop::from_json(&json!({"driver_ok": true, "accessibility": true, "screen_recording": false}));
        assert_eq!(d.next(), Some(Step::ScreenRecording));
        assert!(!d.ready());
        let d = Desktop::from_json(&json!({"driver_ok": true, "accessibility": true, "screen_recording": true}));
        assert!(d.ready());
        assert_eq!(d.next(), None);
    }

    #[test]
    fn ready_needs_the_helper() {
        let d = Desktop::from_json(&json!({"driver_ok": false, "accessibility": true, "screen_recording": true}));
        assert!(!d.ready());
    }

    #[test]
    fn badges() {
        let d = Desktop::from_json(&json!({"driver_ok": true, "accessibility": true, "screen_recording": false}));
        assert_eq!(step_badge(&d, Step::Accessibility, false), StepBadge::On);
        assert_eq!(step_badge(&d, Step::ScreenRecording, false), StepBadge::Off);
        assert_eq!(step_badge(&d, Step::ScreenRecording, true), StepBadge::Waiting);
        let bad = Desktop::from_json(&json!({"driver_ok": true, "error": "helper slow"}));
        assert_eq!(step_badge(&bad, Step::Accessibility, false), StepBadge::CouldntCheck);
    }

    #[test]
    fn waiting_only_on_the_current_step() {
        let d = Desktop::from_json(&json!({"driver_ok": true, "accessibility": false, "screen_recording": false}));
        // screen recording was asked about before, but accessibility comes first
        assert_eq!(step_badge(&d, Step::ScreenRecording, true), StepBadge::Off);
    }

    #[test]
    fn extension_pill() {
        assert!(extension_badge(None).is_none());
        let t = |v: Value| extension_badge(Some(&v)).unwrap().0;
        assert_eq!(t(json!({"connected": true})), "Connected");
        assert_eq!(t(json!({"connected": false})), "Not connected");
        assert_eq!(t(json!({"connected": true, "outdated": true})), "Needs an update");
        assert_eq!(t(json!({"connected": true, "outdated": true, "update": "updating"})), "Updating");
        assert_eq!(t(json!({"connected": false, "update": "updating"})), "Updating");
    }

    #[test]
    fn code_is_grouped() {
        assert_eq!(spaced_code("123456"), "123 456");
        assert_eq!(spaced_code("12"), "12");
    }
}
