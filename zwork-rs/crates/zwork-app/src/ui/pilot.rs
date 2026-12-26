//! Quick control: from any app, Cmd+Shift+Space (Ctrl+Shift+Space elsewhere)
//! opens a small bar in front of everything. "Show me" points at where to
//! click; "Do it" works in the app in front, and asks here before anything the
//! engine's safety gate calls risky (sends, deletes, pays, closes). The engine
//! side is `/api/pilot/*` (zwork-backend/src/pilot); this is the app side, as
//! the Tauri app's PilotBar and PilotPointer.
//!
//! GPUI windows can't hide or move, so the bar and the pointer are closed and
//! opened again. GPUI has no click-through windows either, so the pointer sits
//! beside the element (below it, or above at the screen's bottom) instead of
//! ringing it, and the element stays clickable.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde_json::{json, Value};

use crate::app::{AppEvent, Root};
use crate::runtime::runtime;
use crate::theme::Palette;
use crate::ui::chat::with_alpha;
use crate::ui::page::{self, Kind};
use crate::ui::widgets;

const MAC: bool = cfg!(target_os = "macos");
const BAR_W: f32 = 584.;
const MAX_LINES: usize = 6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Mode {
    #[default]
    Guide,
    Act,
}

impl Mode {
    fn placeholder(self) -> &'static str {
        match self {
            Mode::Guide => "Ask where something is",
            Mode::Act => "Say what to do in this app",
        }
    }
    pub(crate) fn from_pref(s: &str) -> Self {
        if s == "act" { Mode::Act } else { Mode::Guide }
    }
    pub(crate) fn wire(self) -> &'static str {
        match self {
            Mode::Guide => "guide",
            Mode::Act => "act",
        }
    }
}

/// Where an element is on screen, as the engine reports it: macOS points,
/// Windows and Linux screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Frame {
    fn from_json(v: Option<&Value>) -> Option<Self> {
        let v = v?;
        let n = |k: &str| v.get(k).and_then(Value::as_f64).map(|x| x as f32).filter(|x| x.is_finite());
        Some(Frame { x: n("x")?, y: n("y")?, w: n("w")?.max(0.), h: n("h")?.max(0.) })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Line {
    Step(String),
    Answer(String),
    Problem(String),
    Point { label: String, frame: Option<Frame> },
}

/// A risky step waiting for the person's yes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ask {
    pub id: String,
    pub action: String,
    pub reason: String,
}

/// What the pointer does after an event.
#[derive(Debug, PartialEq)]
pub(crate) enum PointerFx {
    Nothing,
    Show { frame: Frame, label: String, asking: bool },
    Hide,
}

#[derive(Default)]
pub(crate) struct Pilot {
    pub mode: Mode,
    pub running: bool,
    pub status: String,
    pub lines: Vec<Line>,
    pub ask: Option<Ask>,
    /// Bumped per run, so a finished run's late events are dropped.
    pub seq: u64,
    pub bar: Option<AnyWindowHandle>,
    pub pointer: Option<AnyWindowHandle>,
    /// The bar's scale, for frames in screen pixels.
    pub scale: f32,
    /// The bar is on its way (windows open in the background).
    pub opening: bool,
    /// Bumped per pointer shown or hidden, so a pointer that opens late after a hide closes again.
    pub pointer_seq: u64,
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

impl Pilot {
    fn push(&mut self, l: Line) {
        self.lines.push(l);
        let extra = self.lines.len().saturating_sub(MAX_LINES);
        self.lines.drain(..extra);
    }

    /// One event of `/api/pilot/run`, as the old bar's `onEvent`.
    pub(crate) fn apply(&mut self, e: &Value) -> PointerFx {
        let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
        match s("type").as_str() {
            "read" => {
                let (app, win) = (s("app"), s("window"));
                self.status = if win.is_empty() { format!("Looking at {app}") } else { format!("Looking at {app}: {win}") };
            }
            "step" => self.push(Line::Step(s("action"))),
            "result" if e.get("ok").and_then(Value::as_bool) == Some(false) => {
                self.push(Line::Problem(format!("{} didn't work: {}", s("action"), s("message"))))
            }
            "blocked" => self.push(Line::Problem(format!("I won't do that: {}. {}.", s("action"), cap(&s("reason"))))),
            "ask" => {
                self.ask = Some(Ask { id: s("id"), action: s("action"), reason: s("reason") });
                if let Some(frame) = Frame::from_json(e.get("frame")) {
                    return PointerFx::Show { frame, label: s("action"), asking: true };
                }
            }
            "point" => {
                let frame = Frame::from_json(e.get("frame"));
                // The first place to click is shown at once; the others wait in the list.
                let first = !self.lines.iter().any(|l| matches!(l, Line::Point { frame: Some(_), .. }));
                self.push(Line::Point { label: s("label"), frame });
                if let (true, Some(frame)) = (first, frame) {
                    return PointerFx::Show { frame, label: s("label"), asking: false };
                }
            }
            "say" => self.push(Line::Answer(s("text"))),
            "done" if !s("text").is_empty() => self.push(Line::Answer(s("text"))),
            "error" => self.push(Line::Problem(s("message"))),
            "end" => {
                self.running = false;
                self.status.clear();
                // A pointer left by a question shouldn't outlive the run.
                if self.ask.take().is_some() {
                    return PointerFx::Hide;
                }
            }
            _ => {}
        }
        PointerFx::Nothing
    }

    /// A task runs only from a quiet bar: never while one runs or a question waits.
    pub(crate) fn can_start(&self, task: &str) -> bool {
        !task.trim().is_empty() && !self.running && self.ask.is_none()
    }

    /// The bar's height for what it shows, so the window hugs the card.
    fn height(&self) -> f32 {
        let mut h = 56.;
        if self.running || !self.lines.is_empty() || self.ask.is_some() {
            // About 72 characters fit a line of the bar; longer lines wrap.
            let rows = |t: &str| (t.chars().count() as f32 / 72.).ceil().max(1.);
            h += 21.;
            for l in &self.lines {
                h += 6. + 16. * match l {
                    Line::Step(t) | Line::Answer(t) | Line::Problem(t) => rows(t),
                    Line::Point { .. } => 1.,
                };
            }
            if self.running && self.ask.is_none() {
                h += 22.;
            }
            if self.ask.is_some() {
                h += 112.;
            }
        }
        h.min(480.)
    }
}

/// Where the pointer window goes: centred under the element (above it when
/// there's no room), kept on the screen. All in logical pixels.
pub(crate) fn pointer_bounds(f: Frame, size: (f32, f32), area: Bounds<Pixels>) -> (Bounds<Pixels>, bool) {
    let (w, h) = size;
    let (ax, ay) = (f32::from(area.origin.x), f32::from(area.origin.y));
    let (aw, ah) = (f32::from(area.size.width), f32::from(area.size.height));
    let x = (f.x + f.w / 2. - w / 2.).clamp(ax, (ax + aw - w).max(ax));
    let above = f.y + f.h + 6. + h > ay + ah;
    let y = if above { f.y - 6. - h } else { f.y + f.h + 6. };
    (Bounds { origin: point(px(x), px(y.max(ay))), size: size_f(w, h) }, above)
}

fn size_f(w: f32, h: f32) -> Size<Pixels> {
    size(px(w), px(h))
}

/// The keyboard shortcut from any app. The manager lives as long as the app
/// (a global, not on the window), and its events reach Root through a channel.
struct Hotkey(#[allow(dead_code)] global_hotkey::GlobalHotKeyManager);
impl Global for Hotkey {}

pub(crate) fn register_shortcut(cx: &mut App) -> Option<async_channel::Receiver<()>> {
    use global_hotkey::hotkey::{Code, HotKey, Modifiers};
    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
    let manager = match GlobalHotKeyManager::new() {
        Ok(m) => m,
        Err(e) => {
            eprintln!("quick control: no shortcut ({e})");
            return None;
        }
    };
    let mods = if MAC { Modifiers::SUPER | Modifiers::SHIFT } else { Modifiers::CONTROL | Modifiers::SHIFT };
    if let Err(e) = manager.register(HotKey::new(Some(mods), Code::Space)) {
        eprintln!("quick control: the shortcut is taken ({e})");
        return None;
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        // shortcut: on Wayland X11 key grabs only fire while a zWork window is in front.
        eprintln!("quick control: on Wayland the shortcut works only from zWork's own windows");
    }
    let (tx, rx) = async_channel::unbounded();
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        if e.state == HotKeyState::Pressed {
            let _ = tx.try_send(());
        }
    }));
    cx.set_global(Hotkey(manager));
    Some(rx)
}

/// The bar window's view: draws Root's quick-control state, so the bar and the
/// rest of zWork share one engine connection, palette and prefs.
pub(crate) struct BarWindow {
    root: WeakEntity<Root>,
    /// The height last asked for: a window manager may refuse it, so ask once per change.
    asked_h: f32,
}

impl Render for BarWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(root) = self.root.upgrade() else {
            window.remove_window();
            return div().into_any_element();
        };
        let want = root.read(cx).pilot.height();
        if (self.asked_h - want).abs() > 1. {
            self.asked_h = want;
            window.resize(size_f(BAR_W, want));
        }
        root.update(cx, |r, cx| r.render_pilot_bar(window, cx))
    }
}

/// The pointer's view: a label and an arrow toward the element.
struct PointerWindow {
    label: SharedString,
    asking: bool,
    above: bool,
    p: Palette,
}

impl Render for PointerWindow {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (p, above) = (self.p, self.above);
        let edge = if self.asking { p.warning_text() } else { p.ink };
        let arrow = widgets::icon(if self.above { IconName::ArrowDown } else { IconName::ArrowUp }, edge, 14.);
        let pill = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .h(px(28.))
            .rounded(px(8.))
            .border_2()
            .border_color(edge)
            .bg(p.paper_raised)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.ink)
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(arrow)
            .child(self.label.clone());
        // The label settles onto its place, like the ring in PilotPointer.tsx (ring-in, 380ms).
        let pill = pill.with_animation(
            "pilot_pointer_in",
            Animation::new(std::time::Duration::from_millis(380)).with_easing(crate::ui::motion::ease_smooth),
            move |d, t| d.opacity(t).relative().top(px(if above { -4.0 } else { 4.0 } * (1.0 - t))),
        );
        div().size_full().flex().items_center().justify_center().bg(p.paper).child(pill)
    }
}

impl Root {
    /// The shortcut: open the bar, or put it away when it's already in front.
    pub(crate) fn pilot_toggle(&mut self, cx: &mut Context<Self>) {
        if self.pilot.opening {
            return;
        }
        if let Some(bar) = self.pilot.bar {
            match bar.update(cx, |_, window, _| window.is_window_active()) {
                Ok(true) => return self.pilot_close(cx),
                Ok(false) => {
                    cx.activate(true);
                    let input = self.pilot_input.clone();
                    let _ = bar.update(cx, |_, window, cx| {
                        window.activate_window();
                        input.update(cx, |s, cx| s.focus(window, cx));
                    });
                    return;
                }
                Err(_) => self.pilot.bar = None,
            }
        }
        self.pilot.mode = Mode::from_pref(&self.prefs.pilot_mode);
        let display = cx.primary_display();
        let area = display.as_ref().map(|d| d.bounds()).unwrap_or(Bounds { origin: point(px(0.), px(0.)), size: size_f(1280., 800.) });
        let x = f32::from(area.origin.x) + (f32::from(area.size.width) - BAR_W) / 2.;
        let bounds = Bounds { origin: point(px(x), area.origin.y + px(96.)), size: size_f(BAR_W, self.pilot.height()) };
        let linux = cfg!(target_os = "linux");
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Linux window managers may still frame it, so give the frame a name.
            titlebar: linux.then(|| TitlebarOptions { title: Some("zWork quick control".into()), ..Default::default() }),
            focus: true,
            show: true,
            // On X11 a pop-up never gets the keyboard, so Linux takes a plain window.
            kind: if linux { WindowKind::Normal } else { WindowKind::PopUp },
            is_resizable: false,
            is_minimizable: false,
            window_decorations: Some(WindowDecorations::Client),
            display_id: display.map(|d| d.id()),
            app_id: Some("zwork-quick-control".into()),
            ..Default::default()
        };
        let weak = cx.entity().downgrade();
        let (input, mode) = (self.pilot_input.clone(), self.pilot.mode);
        let opened = cx.open_window(options, move |window, cx| {
            let on_close = weak.clone();
            // However the bar goes (Esc, the shortcut, the system's close, quitting), a run stops.
            window.on_window_should_close(cx, move |_, cx| {
                let _ = on_close.update(cx, |r, cx| r.pilot_closed(cx));
                true
            });
            input.update(cx, |s, cx| {
                s.set_placeholder(mode.placeholder(), window, cx);
                s.focus(window, cx);
            });
            cx.new(|_| BarWindow { root: weak.clone(), asked_h: 0. })
        });
        self.pilot.opening = true;
        cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let opened = opened.await;
            let _ = this.update(cx, |r, cx| {
                r.pilot.opening = false;
                match opened {
                    Ok(handle) => {
                        let handle: AnyWindowHandle = handle.into();
                        r.pilot.scale = handle.update(cx, |_, window, _| window.scale_factor()).unwrap_or(1.);
                        r.pilot.bar = Some(handle);
                        cx.activate(true);
                    }
                    Err(e) => r.toast(format!("Quick control couldn't open: {e}")),
                }
            });
        })
        .detach();
    }

    /// Closes the bar from zWork's side (Esc, the shortcut).
    pub(crate) fn pilot_close(&mut self, cx: &mut Context<Self>) {
        let bar = self.pilot.bar.take();
        self.pilot_closed(cx);
        // Later, not now: Esc arrives while the bar's own window is being updated.
        if let Some(bar) = bar {
            cx.defer(move |cx| {
                let _ = bar.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    /// The bar is going away: stop a run and take the pointer down.
    fn pilot_closed(&mut self, cx: &mut Context<Self>) {
        self.pilot.bar = None;
        if self.pilot.running {
            self.pilot_stop(cx);
        }
        // Events already on their way belong to a run that's over.
        self.pilot.seq += 1;
        self.pilot.running = false;
        self.pilot.ask = None;
        self.pilot.status.clear();
        self.pilot_hide_pointer(cx);
    }

    /// zWork's main window is gone: nothing may stay open or running.
    pub(crate) fn pilot_shutdown(&mut self, cx: &mut App) {
        if self.pilot.running {
            let api = self.api.clone();
            runtime().spawn(async move { api.post("/api/pilot/stop", json!({})).await });
        }
        for w in [self.pilot.bar.take(), self.pilot.pointer.take()].into_iter().flatten() {
            let _ = w.update(cx, |_, window, _| window.remove_window());
        }
    }

    pub(crate) fn pilot_set_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        self.pilot.mode = mode;
        self.prefs.pilot_mode = mode.wire().into();
        self.prefs.save(&self.prefs_path);
        self.pilot_input.update(cx, |s, cx| {
            s.set_placeholder(mode.placeholder(), window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn pilot_start(&mut self, cx: &mut Context<Self>) {
        let task = self.pilot_input.read(cx).value().trim().to_string();
        if !self.pilot.can_start(&task) {
            return;
        }
        self.pilot_hide_pointer(cx);
        self.pilot.lines.clear();
        self.pilot.status = "Reading the app in front".into();
        self.pilot.running = true;
        self.pilot.seq += 1;
        let (seq, mode, api, tx) = (self.pilot.seq, self.pilot.mode, self.api.clone(), self.tx.clone());
        runtime().spawn(async move {
            let send = |ev: Value| {
                let tx = tx.clone();
                async move {
                    let _ = tx.send(AppEvent::Pilot { seq, ev }).await;
                }
            };
            match api.open_post_stream("/api/pilot/run", json!({ "task": task, "mode": mode.wire() })).await {
                Ok(mut stream) => {
                    let mut ended = false;
                    while let Some(ev) = stream.next_event().await {
                        ended |= ev.get("type").and_then(Value::as_str) == Some("end");
                        send(ev).await;
                    }
                    if !ended {
                        send(json!({ "type": "end" })).await;
                    }
                }
                Err(_) => {
                    send(json!({ "type": "error", "message": "zWork's engine isn't answering. Try again in a moment." })).await;
                    send(json!({ "type": "end" })).await;
                }
            }
        });
        cx.notify();
    }

    pub(crate) fn pilot_event(&mut self, seq: u64, ev: Value, cx: &mut Context<Self>) {
        if seq != self.pilot.seq {
            return;
        }
        let asked = self.pilot.ask.is_none() && ev.get("type").and_then(Value::as_str) == Some("ask");
        match self.pilot.apply(&ev) {
            PointerFx::Show { frame, label, asking } if self.pilot.bar.is_some() => self.pilot_show_pointer(frame, label, asking, cx),
            PointerFx::Show { .. } => {}
            PointerFx::Hide => self.pilot_hide_pointer(cx),
            PointerFx::Nothing => {}
        }
        // A question takes the keyboard to Stop: going ahead takes a deliberate choice.
        // When the run ends, the box gets it back.
        let (input, stop) = (self.pilot_input.clone(), self.pilot_stop_focus.clone());
        let ended = !self.pilot.running && self.pilot.ask.is_none();
        if let Some(bar) = self.pilot.bar.filter(|_| asked || ended) {
            let _ = bar.update(cx, |_, window, cx| {
                if asked {
                    // On Linux the bar isn't kept on top, so a question comes to the front.
                    window.activate_window();
                    window.focus(&stop, cx);
                } else {
                    input.update(cx, |s, cx| s.focus(window, cx));
                }
            });
        }
        cx.notify();
    }

    pub(crate) fn pilot_stop(&mut self, cx: &mut Context<Self>) {
        let api = self.api.clone();
        runtime().spawn(async move { api.post("/api/pilot/stop", json!({})).await });
        self.pilot_hide_pointer(cx);
        // If the engine doesn't end the run soon, end it here.
        let (seq, tx) = (self.pilot.seq, self.tx.clone());
        runtime().spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            let _ = tx.send(AppEvent::Pilot { seq, ev: json!({ "type": "end" }) }).await;
        });
        cx.notify();
    }

    pub(crate) fn pilot_answer(&mut self, allow: bool, cx: &mut Context<Self>) {
        let Some(ask) = self.pilot.ask.take() else { return };
        let api = self.api.clone();
        runtime().spawn(async move { api.post("/api/pilot/answer", json!({ "id": ask.id, "allow": allow })).await });
        self.pilot_hide_pointer(cx);
        if !allow {
            self.pilot.status = "Stopping".into();
        }
        cx.notify();
    }

    /// Esc: no to a question, then stop a run, then close the bar.
    pub(crate) fn pilot_escape(&mut self, cx: &mut Context<Self>) {
        if self.pilot.ask.is_some() {
            self.pilot_answer(false, cx);
        } else if self.pilot.running {
            self.pilot_stop(cx);
        } else {
            self.pilot_close(cx);
        }
    }

    fn pilot_show_pointer(&mut self, frame: Frame, label: String, asking: bool, cx: &mut Context<Self>) {
        self.pilot_hide_pointer(cx);
        // macOS frames are points, the same as GPUI's pixels; elsewhere they are screen pixels.
        // shortcut: uses the bar's scale, so an element on another monitor of another scale lands off.
        let k = if MAC { 1. } else { self.pilot.scale.max(1.) };
        let f = Frame { x: frame.x / k, y: frame.y / k, w: frame.w / k, h: frame.h / k };
        let center = point(px(f.x + f.w / 2.), px(f.y + f.h / 2.));
        let displays = cx.displays();
        let Some(area) = displays.iter().map(|d| d.bounds()).find(|b| b.contains(&center)).or_else(|| displays.first().map(|d| d.bounds())) else {
            return;
        };
        let w = (label.chars().count() as f32 * 7. + 56.).clamp(120., 360.);
        let (bounds, above) = pointer_bounds(f, (w, 36.), area);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            // Never takes the keyboard: Stop and the box keep it.
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("zwork-quick-control".into()),
            ..Default::default()
        };
        let p = self.palette;
        let label: SharedString = label.into();
        let opened = cx.open_window(options, move |_, cx| cx.new(|_| PointerWindow { label, asking, above, p }));
        let want = self.pilot.pointer_seq;
        cx.spawn(async move |this: WeakEntity<Root>, cx: &mut AsyncApp| {
            let Ok(handle) = opened.await else { return };
            let handle: AnyWindowHandle = handle.into();
            let late = this.update(cx, |r, _| {
                let late = r.pilot.pointer_seq != want;
                if !late {
                    r.pilot.pointer = Some(handle);
                }
                late
            });
            if late.unwrap_or(true) {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            }
        })
        .detach();
    }

    fn pilot_hide_pointer(&mut self, cx: &mut Context<Self>) {
        self.pilot.pointer_seq += 1;
        if let Some(w) = self.pilot.pointer.take() {
            cx.defer(move |cx| {
                let _ = w.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    pub(crate) fn render_pilot_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let busy = self.pilot.running || self.pilot.ask.is_some();
        let input = Input::new(&self.pilot_input).appearance(false).bordered(false).disabled(busy).text_size(px(14.));
        let right: AnyElement = if self.pilot.running {
            page::button("pilot_stop", "Stop", Kind::Secondary).icon(IconName::Square).small().on(&p, window, cx, |this, _, cx| this.pilot_stop(cx))
        } else {
            crate::ui::views::segmented(
                "pilot_mode",
                &[(Mode::Guide, "Show me", None), (Mode::Act, "Do it", None)],
                &self.pilot.mode,
                &p,
                cx,
                |this, mode, window, cx| this.pilot_set_mode(mode, window, cx),
            )
        };
        let head = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .h(px(40.))
            .child(div().flex_1().min_w(px(0.)).child(input))
            .child(right);
        let mut card = div()
            .id("pilot_bar")
            .size_full()
            .flex()
            .flex_col()
            .bg(p.paper_raised)
            .border_1()
            .border_color(p.line)
            .text_color(p.ink)
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _w, cx| {
                if ev.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.pilot_escape(cx);
                }
            }))
            .child(div().p(px(8.)).child(head));

        if busy || !self.pilot.lines.is_empty() {
            let mut list = div().flex().flex_col().gap(px(6.)).px(px(12.)).py(px(10.)).border_t_1().border_color(p.line_soft);
            // The question first, so it's never cut off by a long list.
            if let Some(ask) = &self.pilot.ask {
                let stop = page::button("pilot_ask_stop", "Stop", Kind::Secondary)
                    .focus(self.pilot_stop_focus.clone())
                    .on(&p, window, cx, |this, _, cx| this.pilot_answer(false, cx));
                let go = page::button("pilot_ask_go", "Go ahead", Kind::Primary).on(&p, window, cx, |this, _, cx| this.pilot_answer(true, cx));
                list = list.child(
                    div()
                        .id("pilot_ask")
                        .mb(px(4.))
                        .p(px(12.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(with_alpha(p.warning, 0.4))
                        .bg(with_alpha(p.warning, 0.1))
                        .role(Role::AlertDialog)
                        .aria_label("Check before this step")
                        .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).child(format!("{}?", ask.action)))
                        .child(div().mt(px(2.)).text_size(px(12.5)).text_color(p.ink_soft).child(format!("{}. zWork waits for you before doing it.", cap(&ask.reason))))
                        .child(div().mt(px(10.)).flex().flex_row().justify_end().gap(px(8.)).child(stop).child(go)),
                );
            }
            for (i, l) in self.pilot.lines.iter().enumerate() {
                let row = div().flex().flex_row().items_start().gap(px(8.)).min_w(px(0.)).text_size(px(13.)).line_height(px(16.));
                list = list.child(match l {
                    Line::Step(t) => row.text_color(p.ink_muted).child(div().flex_1().min_w(px(0.)).child(t.clone())).into_any_element(),
                    Line::Answer(t) => row.child(div().flex_1().min_w(px(0.)).child(t.clone())).into_any_element(),
                    Line::Problem(t) => row
                        .child(div().mt(px(5.)).flex_none().size(px(6.)).rounded_full().bg(p.warning))
                        .child(div().flex_1().min_w(px(0.)).child(t.clone()))
                        .into_any_element(),
                    Line::Point { label, frame } => {
                        let (label, frame) = (label.clone(), *frame);
                        let tip: SharedString = if frame.is_some() { "Show it again".into() } else { "Not on screen right now".into() };
                        row.id(SharedString::from(format!("pilot_point_{i}")))
                            .rounded(px(6.))
                            .when(frame.is_some(), |d| d.cursor_pointer().hover(move |s| s.bg(p.overlay_hover)))
                            .role(Role::Button)
                            .aria_label(tip.clone())
                            .tooltip(move |window, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _w, cx| {
                                if let Some(f) = frame {
                                    this.pilot_show_pointer(f, label.clone(), false, cx);
                                }
                            }))
                            .child(widgets::icon(IconName::MousePointerClick, p.ink_muted, 14.))
                            .child(div().min_w(px(0.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(match l {
                                Line::Point { label, .. } => label.clone(),
                                _ => String::new(),
                            }))
                            .into_any_element()
                    }
                });
            }
            if self.pilot.running && self.pilot.ask.is_none() && !self.pilot.status.is_empty() {
                list = list.child(
                    div().flex().flex_row().items_center().gap(px(8.)).text_size(px(13.)).text_color(p.ink_muted).child(widgets::icon(IconName::LoaderCircle, p.ink_muted, 14.)).child(self.pilot.status.clone()),
                );
            }
            // Steps fold in when the list first appears in the bar (PilotBar.tsx animate-fold-in).
            card = card.child(list.with_animation(
                "pilot_list_in",
                Animation::new(std::time::Duration::from_millis(300)).with_easing(crate::ui::motion::ease_smooth),
                |d, t| d.opacity(t),
            ));
        }
        card.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    fn run(events: &[Value]) -> (Pilot, Vec<PointerFx>) {
        let mut p = Pilot { running: true, ..Default::default() };
        let fx = events.iter().map(|e| p.apply(e)).collect();
        (p, fx)
    }

    #[test]
    fn events_become_lines() {
        let (p, _) = run(&[
            json!({ "type": "read", "app": "Mail", "window": "Inbox" }),
            json!({ "type": "step", "action": "Press Reply" }),
            json!({ "type": "result", "ok": false, "action": "Press Reply", "message": "it's greyed out" }),
            json!({ "type": "result", "ok": true, "action": "Type hello" }),
            json!({ "type": "blocked", "action": "Type sudo", "reason": "that runs as the system" }),
            json!({ "type": "say", "text": "It's in the top bar." }),
            json!({ "type": "error", "message": "The driver stopped." }),
        ]);
        assert_eq!(p.status, "Looking at Mail: Inbox");
        assert_eq!(
            p.lines,
            vec![
                Line::Step("Press Reply".into()),
                Line::Problem("Press Reply didn't work: it's greyed out".into()),
                Line::Problem("I won't do that: Type sudo. That runs as the system.".into()),
                Line::Answer("It's in the top bar.".into()),
                Line::Problem("The driver stopped.".into()),
            ]
        );
    }

    #[test]
    fn only_the_first_place_is_pointed_at_and_lines_stay_few() {
        let f = json!({ "x": 10, "y": 20, "w": 30, "h": 40 });
        let (p, fx) = run(&[
            json!({ "type": "point", "label": "Settings", "frame": null }),
            json!({ "type": "point", "label": "Send", "frame": f }),
            json!({ "type": "point", "label": "Later", "frame": f }),
        ]);
        assert_eq!(fx[0], PointerFx::Nothing);
        assert_eq!(fx[1], PointerFx::Show { frame: Frame { x: 10., y: 20., w: 30., h: 40. }, label: "Send".into(), asking: false });
        assert_eq!(fx[2], PointerFx::Nothing);
        let (p2, _) = run(&(0..9).map(|i| json!({ "type": "step", "action": format!("s{i}") })).collect::<Vec<_>>());
        assert_eq!(p2.lines.len(), MAX_LINES);
        assert_eq!(p2.lines[0], Line::Step("s3".into()));
        assert_eq!(p.lines.len(), 3);
    }

    #[test]
    fn a_question_waits_and_ends_with_the_run() {
        let (mut p, fx) = run(&[json!({ "type": "ask", "id": "a1", "action": "Press Send", "reason": "it sends the email", "frame": { "x": 1, "y": 2, "w": 3, "h": 4 } })]);
        assert!(matches!(fx[0], PointerFx::Show { asking: true, .. }));
        assert_eq!(p.ask.as_ref().map(|a| a.id.as_str()), Some("a1"));
        assert_eq!(p.apply(&json!({ "type": "end" })), PointerFx::Hide);
        assert!(!p.running && p.ask.is_none() && p.status.is_empty());
        // No question open: the end leaves the pointer to the bar.
        assert_eq!(p.apply(&json!({ "type": "end" })), PointerFx::Nothing);
    }

    #[test]
    fn pointer_sits_beside_the_element_and_on_screen() {
        let area = Bounds { origin: point(px(0.), px(0.)), size: size(px(1000.), px(800.)) };
        let (b, above) = pointer_bounds(Frame { x: 100., y: 100., w: 50., h: 20. }, (120., 36.), area);
        assert!(!above);
        assert_eq!((f32::from(b.origin.x), f32::from(b.origin.y)), (65., 126.));
        let (b, above) = pointer_bounds(Frame { x: 980., y: 780., w: 20., h: 20. }, (120., 36.), area);
        assert!(above);
        assert_eq!((f32::from(b.origin.x), f32::from(b.origin.y)), (880., 738.));
        let (b, _) = pointer_bounds(Frame { x: -40., y: 10., w: 20., h: 10. }, (120., 36.), area);
        assert_eq!(f32::from(b.origin.x), 0.);
    }

    #[test]
    fn enter_runs_nothing_while_busy() {
        let mut p = Pilot::default();
        assert!(p.can_start("open settings"));
        assert!(!p.can_start("  "));
        p.ask = Some(Ask { id: "a".into(), action: "Press Send".into(), reason: "it sends".into() });
        assert!(!p.can_start("go"));
        p.ask = None;
        p.running = true;
        assert!(!p.can_start("go"));
    }

    #[test]
    fn mode_round_trips() {
        assert_eq!(Mode::from_pref("act"), Mode::Act);
        assert_eq!(Mode::from_pref(""), Mode::Guide);
        assert_eq!(Mode::from_pref(Mode::Act.wire()), Mode::Act);
    }
}
