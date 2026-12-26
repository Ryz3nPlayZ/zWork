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
            let bounds = Bounds::centered(None, size(px(1180.0), px(760.0)), cx);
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
