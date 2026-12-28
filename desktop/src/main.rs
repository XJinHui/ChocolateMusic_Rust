#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use chocolatemusic_lib::{audio::Player, paths::AppPaths, state::AppState};
use gpui_kit::*;
use std::sync::Arc;

fn main() {
    let runtime = tokio::runtime::Runtime::new().expect("无法启动后台任务");
    let _entered = runtime.enter();
    let (sender, events) = tokio::sync::mpsc::unbounded_channel();
    let player = Player::new()
        .map(|p| p.with_events(sender))
        .map_err(|e| eprintln!("[audio] {e}"))
        .ok();
    let state = Arc::new(AppState::new(AppPaths::resolve(), player));
    gpui_kit::application()
        .with_assets(assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            component::Theme::change(component::ThemeMode::Light, None, cx);
            let app = state.clone();
            cx.on_window_closed(move |cx, _| {
                if cx.windows().is_empty() {
                    if let Some(update) = app.pending_update.lock().unwrap().take()
                        && let Err(err) = update.launch(false)
                    {
                        eprintln!("{err}");
                    }
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1100.), px(750.)),
                    cx,
                ))),
                window_min_size: Some(size(px(900.), px(600.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("巧克力音乐".into()),
                    appears_transparent: cfg!(windows),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| ui::MusicView::new(state, events, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opening.await {
                    eprintln!("无法打开窗口: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
}
