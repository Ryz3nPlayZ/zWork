#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod dictation;
mod api;
mod attach;
mod app;
pub mod artifacts;
mod assets;
mod backend;
mod cloud_auth;
mod files;
mod markdown;
mod model;
mod palette;
mod prefs;
mod runtime;
mod schedule;
mod stream_run;
mod slash;
mod theme;
mod ui;
mod ui_blocks;
mod window_lock;

use std::borrow::Cow;

use gpui_kit::*;

use crate::app::{
    ActionFocusComposer, ActionNewChat, ActionOpenSettings, ActionQuit, ActionSearch, ActionToggleSidebar, Root,
};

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
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx| {
            gpui_kit::init(cx);
            load_fonts(cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-n", ActionNewChat, None),
                KeyBinding::new("ctrl-b", ActionToggleSidebar, None),
                KeyBinding::new("ctrl-shift-b", ActionToggleSidebar, None),
                KeyBinding::new("ctrl-l", ActionFocusComposer, None),
                KeyBinding::new("ctrl-comma", ActionOpenSettings, None),
                KeyBinding::new("secondary-k", ActionSearch, None),
                KeyBinding::new("ctrl-q", ActionQuit, None),
            ]);
            let bounds = Bounds::centered(None, size(px(1180.0), px(760.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(860.0), px(560.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("zWork".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(14.), px(12.))),
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let root = cx.new(|cx| Root::new(window, cx));
                let handle = root.read(cx).focus_handle.clone();
                window.focus(&handle, cx);
                root
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
