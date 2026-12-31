#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod dictation;
mod api;
mod attach;
mod app;
mod appearance;
pub mod artifacts;
mod assets;
mod backend;
mod clock;
mod cloud_auth;
mod crash;
mod files;
mod markdown;
mod model;
mod open;
mod palette;
mod plain;
mod prefs;
mod reduce_motion;
mod runtime;
mod schedule;
mod shortcuts;
mod single;
mod stream_run;
mod slash;
mod theme;
mod ui;
mod genui;
mod ui_blocks;
mod wallpaper;
mod window_lock;

use std::borrow::Cow;

use gpui_kit::*;

use crate::app::Root;

fn load_fonts(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(&include_bytes!("../assets/fonts/Inter-Light.ttf")[..]),
        Cow::Borrowed(&include_bytes!("../assets/fonts/Inter-Regular.ttf")[..]),
        Cow::Borrowed(&include_bytes!("../assets/fonts/Inter-Italic.ttf")[..]),
        Cow::Borrowed(&include_bytes!("../assets/fonts/Inter-Medium.ttf")[..]),
        Cow::Borrowed(&include_bytes!("../assets/fonts/Inter-SemiBold.ttf")[..]),
        Cow::Borrowed(&include_bytes!("../assets/fonts/Inter-Bold.ttf")[..]),
        Cow::Borrowed(&include_bytes!("../assets/fonts/InstrumentSerif-Regular.ttf")[..]),
        Cow::Borrowed(&include_bytes!("../assets/fonts/InstrumentSerif-Italic.ttf")[..]),
    ];
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("failed to load bundled fonts: {e}");
    }
    let theme = gpui_kit::component::theme::Theme::global_mut(cx);
    theme.font_family = "Inter".into();
    theme.mono_font_family = "Consolas".into();
    theme.font_size = px(14.);
    theme.mono_font_size = px(12.5);
}

/// In the middle of the screen, and never larger than what the taskbar or dock
/// leaves free: the message box is at the bottom of the window.
fn first_bounds(free: Option<Bounds<Pixels>>) -> Bounds<Pixels> {
    let wanted = size(px(1180.0), px(760.0));
    match free {
        Some(free) => Bounds::centered_at(free.center(), wanted.min(&free.size)),
        None => Bounds::new(point(px(0.0), px(0.0)), wanted),
    }
}

#[cfg(test)]
mod first_bounds_tests {
    // Not `super::*`: gpui has its own `test`.
    use super::{first_bounds, point, px, size, Bounds};

    #[test]
    fn the_window_fits_above_the_taskbar_of_a_small_laptop() {
        let free = |w, h| Some(Bounds::new(point(px(0.0), px(0.0)), size(px(w), px(h))));
        assert_eq!(first_bounds(free(1093.0, 574.0)), free(1093.0, 574.0).unwrap());
        let large = first_bounds(free(1920.0, 1040.0));
        assert_eq!(large, Bounds::new(point(px(370.0), px(140.0)), size(px(1180.0), px(760.0))));
    }
}

fn main() {
    crash::install();
    std::sync::LazyLock::force(&backend::STARTED);
    let single = match single::claim(&backend::BackendPaths::resolve().data_dir, single::WAIT) {
        Ok(single) => single,
        Err(single::Open::Shown) => return,
        Err(single::Open::Stuck) => return single::say_stuck(),
    };
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            gpui_kit::init(cx);
            load_fonts(cx);
            // Less motion when the system asks for it, read off the main thread.
            cx.spawn(async move |cx| {
                let less = cx.background_spawn(async { reduce_motion::system_wants_less() }).await;
                let _ = cx.update(|cx| cx.set_reduce_motion(less));
            })
            .detach();
            cx.bind_keys(shortcuts::bindings());
            let bounds = first_bounds(cx.primary_display().map(|d| d.visible_bounds()));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(860.0), px(560.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some(backend::APP_NAME.into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(20.), px(25.))),
                }),
                ..Default::default()
            };
            let window = gpui_kit::open_window(options, cx, |window, cx| {
                let root = cx.new(|cx| Root::new(window, cx));
                let handle = root.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
                root
            });
            // Without a window there is nothing to close, so the app would sit
            // in the background unseen. Say why and stop.
            cx.spawn(async move |cx| {
                let (window, _) = match window.await {
                    Ok(window) => window,
                    Err(e) => {
                        eprintln!("zWork could not open its window: {e:#}");
                        cx.update(|cx| cx.quit());
                        return;
                    }
                };
                // Opened again: bring this window forward.
                while let Ok(call) = single.calls.recv().await {
                    let front = window.update(cx, |_, window, cx| {
                        cx.activate(true);
                        window.activate_window();
                    });
                    if front.is_ok() {
                        single::shown(call);
                    }
                }
            })
            .detach();
            cx.activate(true);
        });
}
