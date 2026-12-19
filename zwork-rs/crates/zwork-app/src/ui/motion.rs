//! House motion tokens and helpers for the zWork shell.
//!
//! Mirrors `app/src/index.css` (`.press`, `.logo-hover-trigger`, `@keyframes fade-in`
//! / `menu-in`) and `tailwind.config.js` (`ease-smooth`, `ease-snap`).
//!
//! GPUI 0.3 has no CSS transitions and no box transforms, so:
//!   * hover / press / layout values use gpui-base's keyed `transition` (CSS-like:
//!     interruptible, reverses mid-flight, honours reduced motion), which also
//!     drives the sidebar logo spin (900ms hover transition on the SVG's
//!     transform, unwinding smoothly on hover-out), and
//!   * enter animations (menus, toast) use `with_animation`, which replays
//!     whenever the element (or its animation key) mounts.
//!
//! `.press:active { transform: scale(0.97) }` is emulated as an animated opacity
//! dip (boxes cannot be scaled in GPUI; only SVGs can be transformed).

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::{self, Interpolate, Transition};
use gpui_kit::prelude::*;
use gpui_kit::*;

/// House hover colour transition: 140ms ease.
pub const DUR_HOVER: Duration = Duration::from_millis(140);
/// House press feedback: 120ms ease.
pub const DUR_PRESS: Duration = Duration::from_millis(120);
/// `fade-in`: 180ms.
pub const DUR_FADE: Duration = Duration::from_millis(180);
/// Sidebar width / pane left / window controls left: 200ms ease-out.
pub const DUR_PANE: Duration = Duration::from_millis(200);
/// `menu-in`: 260ms snap.
pub const DUR_MENU: Duration = Duration::from_millis(260);
/// Logo spin on hover: 900ms smooth.
pub const DUR_LOGO: Duration = Duration::from_millis(900);
/// Caption button hover colour fade: 100ms (`transition-colors duration-100`).
pub const DUR_CAPTION: Duration = Duration::from_millis(100);
/// `.logo-hover-trigger:hover .logo-spin-target { scale(1.12) }`.
pub const LOGO_SCALE: f32 = 1.12;
/// `.press:active` target scale (documented token; boxes can't scale in GPUI).
#[allow(dead_code)]
pub const PRESS_SCALE: f32 = 0.97;
/// Opacity dip used to emulate the 0.97 press scale on boxes.
pub const PRESS_OPACITY_DIP: f32 = 0.07;

/// ease-smooth: `cubic-bezier(0.22, 1, 0.36, 1)` — reveals, layout, panels.
pub fn ease_smooth(t: f32) -> f32 {
    base::animation::cubic_bezier(0.22, 1.0, 0.36, 1.0)(t)
}

/// ease-snap: `cubic-bezier(.32, .72, 0, 1)` — menus, popovers.
pub fn ease_snap(t: f32) -> f32 {
    base::animation::cubic_bezier(0.32, 0.72, 0.0, 1.0)(t)
}

/// A transition policy with the house smooth curve.
pub fn smooth(d: Duration) -> Transition {
    Transition::new(d).ease(ease_smooth)
}

/// A transition policy with the house snap curve (menus, Glide highlights).
pub fn snap(d: Duration) -> Transition {
    Transition::new(d).ease(ease_snap)
}

/// Keyed transition of an arbitrary interpolated value inside the caller's
/// current element scope (e.g. a Glide highlight's `top`). Re-targets smoothly
/// when the target changes mid-flight and requests frames while running.
pub fn tween_value<T>(
    channel: &'static str,
    target: T,
    policy: Transition,
    window: &mut Window,
    cx: &mut App,
) -> T
where
    T: Interpolate + PartialEq + 'static,
{
    base::transition(channel, target, policy, window, cx)
}

/// Namespaced keyed-state id (`ns-name`).
pub fn key(ns: &'static str, name: impl Into<SharedString>) -> ElementId {
    ElementId::NamedChild(Arc::new(ElementId::Name(ns.into())), name.into())
}

/// Linear channel interpolation between two palette colours (hue/alpha aware).
pub fn mix(a: impl Into<Hsla>, b: impl Into<Hsla>, t: f32) -> Hsla {
    let a: Hsla = a.into();
    let b: Hsla = b.into();
    a.interpolate(&b, t.clamp(0.0, 1.0))
}

/// [`mix`] converted back to `Rgba` (for APIs such as `widgets::icon`).
pub fn mix_rgb(a: Rgba, b: Rgba, t: f32) -> Rgba {
    mix(a, b, t).to_rgb()
}

/// A transparent twin of `c` (same hue, zero alpha) so hover fades only alpha.
pub fn clear(c: Rgba) -> Rgba {
    c.opacity(0.0)
}

/// Per-element hover + press state stored in the window's keyed state, so the
/// shell needs no new `Root` fields. Create it once per render, sample it for
/// animated values, and attach its listeners to the element.
#[derive(Clone)]
pub struct Feel {
    scope: ElementId,
    hovered: Entity<bool>,
    pressed: Entity<bool>,
}

/// A sampled frame of [`Feel`].
#[derive(Clone, Copy, Debug)]
pub struct Fx {
    pub hovered: bool,
    pub pressed: bool,
    /// 0→1 animated hover amount (house 140ms ease).
    pub hover: f32,
    /// 0→1 animated press amount (house 120ms ease).
    pub press: f32,
}

impl Feel {
    pub fn new(id: ElementId, window: &mut Window, cx: &mut App) -> Self {
        window.with_id(id.clone(), |window| {
            let hovered = window.use_keyed_state("feel.hovered", cx, |_, _| false);
            let pressed = window.use_keyed_state("feel.pressed", cx, |_, _| false);
            Self { scope: id, hovered, pressed }
        })
    }

    pub fn sample(&self, window: &mut Window, cx: &mut App) -> Fx {
        self.sample_for(DUR_HOVER, window, cx)
    }

    /// Sample with a custom hover duration (the caption buttons use 100ms).
    pub fn sample_for(&self, hover_dur: Duration, window: &mut Window, cx: &mut App) -> Fx {
        let hovered = *self.hovered.read(cx);
        let pressed = *self.pressed.read(cx);
        let (hover, press) = window.with_id(self.scope.clone(), |window| {
            let hover: f32 = base::transition(
                "feel.hover",
                if hovered { 1.0_f32 } else { 0.0 },
                smooth(hover_dur),
                window,
                cx,
            );
            let press: f32 = base::transition(
                "feel.press",
                if pressed { 1.0_f32 } else { 0.0 },
                smooth(DUR_PRESS),
                window,
                cx,
            );
            (hover, press)
        });
        Fx { hovered, pressed, hover, press }
    }

    /// An extra animated 0..1 channel keyed to this element (e.g. fade-in of a
    /// hover-revealed row action). `channel` must be unique within the element.
    pub fn tween(&self, channel: &'static str, target: f32, dur: Duration, window: &mut Window, cx: &mut App) -> f32 {
        window.with_id(self.scope.clone(), |window| {
            base::transition(channel, target, smooth(dur), window, cx)
        })
    }

    /// `.on_hover(...)`: flips hovered, clears pressed on leave. Notifying the
    /// keyed entity re-renders the view that created it (GPUI observes keyed state).
    pub fn on_hover(&self) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        self.on_hover_with(|_, _, _| {})
    }

    /// Like [`Feel::on_hover`], but also forwards the hover change to `extra`
    /// (used to drive a group's sliding Glide highlight). GPUI only allows one
    /// hover listener per element, so both have to share this closure.
    pub fn on_hover_with(
        &self,
        extra: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let hovered = self.hovered.clone();
        let pressed = self.pressed.clone();
        move |is_hovered: &bool, window: &mut Window, cx: &mut App| {
            let h = *is_hovered;
            if *hovered.read(cx) != h {
                hovered.update(cx, |v, cx| {
                    *v = h;
                    cx.notify();
                });
            }
            if !h && *pressed.read(cx) {
                pressed.update(cx, |v, cx| {
                    *v = false;
                    cx.notify();
                });
            }
            extra(h, window, cx);
        }
    }

    /// `.on_mouse_down(MouseButton::Left, ...)`: pressed = true.
    pub fn on_down(&self) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let pressed = self.pressed.clone();
        move |_ev: &MouseDownEvent, _window: &mut Window, cx: &mut App| {
            pressed.update(cx, |v, cx| {
                if !*v {
                    *v = true;
                    cx.notify();
                }
            });
        }
    }

    /// `.on_mouse_up(MouseButton::Left, ...)` / `.on_mouse_up_out(...)`: pressed = false.
    pub fn on_up(&self) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
        let pressed = self.pressed.clone();
        move |_ev: &MouseUpEvent, _window: &mut Window, cx: &mut App| {
            if *pressed.read(cx) {
                pressed.update(cx, |v, cx| {
                    *v = false;
                    cx.notify();
                });
            }
        }
    }
}

impl Fx {
    /// Blend `rest → hover` by the animated hover amount.
    pub fn mix(&self, rest: Rgba, hover: Rgba) -> Hsla {
        mix(rest, hover, self.hover)
    }

    /// Opacity with the `.press` dip applied.
    pub fn press_opacity(&self) -> f32 {
        1.0 - PRESS_OPACITY_DIP * self.press
    }
}

/// Sidebar open amount: 0 (collapsed) → 1 (expanded), 200ms house smooth.
/// Layout callers derive the sidebar width, pane left and controls left from it.
pub fn sidebar_t(open: bool, window: &mut Window, cx: &mut App) -> f32 {
    window.with_id("shell.sidebar", |window| {
        base::transition(
            "t",
            if open { 1.0_f32 } else { 0.0 },
            smooth(DUR_PANE),
            window,
            cx,
        )
    })
}

/// `animate-fade-in`: opacity 0→1 plus a 2px rise, 180ms ease-out (house smooth).
#[allow(dead_code)]
pub fn fade_in<E>(el: E, id: impl Into<ElementId>) -> AnimationElement<E>
where
    E: IntoElement + Styled + 'static,
{
    el.with_animation(id, Animation::new(DUR_FADE).with_easing(ease_smooth), |el, d| {
        el.opacity(d).top(px(2.0 * (1.0 - d)))
    })
}
