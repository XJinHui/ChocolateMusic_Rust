use super::{Collection, Load, MusicView, Page};
use chocolate_core::{Music, Playlist, SearchResult};
use chocolatemusic_lib::download::Progress;
use chocolatemusic_lib::{paths::AppPaths, state::AppState};
use gpui_kit::{AppContext, TestAppContext, base::Root, px, size, test::TestWindowExt};
use std::sync::Arc;

fn download_fixture(
    progress: Progress,
) -> (
    super::downloads::Download,
    tokio::sync::oneshot::Receiver<()>,
) {
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    (
        super::downloads::Download {
            progress: tokio::sync::watch::channel(progress).1,
            cancel: Some(cancel),
            fill: super::Tween::fixed(match progress {
                Progress::Transferring {
                    received, total, ..
                } if total > 0 => received as f32 / total as f32,
                _ => 0.,
            }),
        },
        cancelled,
    )
}

#[gpui_kit::test]
fn download_locks_quality_and_only_cancels_before_writing(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _entered = runtime.enter();
    let temp = tempfile::tempdir().unwrap();
    let (handle, view) = test_window(cx, test_state(&temp));
    cx.update_window(handle.into(), |_, window, cx| {
        let (downloading, mut cancelled) = download_fixture(Progress::Transferring {
            received: 2000,
            total: 0,
            bytes_per_second: 1024,
        });
        view.update(cx, |v, cx| {
            v.pending_download = Some((songs().music.remove(0), 1));
            v.active_download = Some(downloading);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.find("download-progress").visible());
        window.click(("download-tier", 2usize), cx);
        assert_eq!(view.read(cx).pending_download.as_ref().unwrap().1, 1);
        window.click("cancel-download", cx);
        cancelled.try_recv().unwrap();
        view.update(cx, |v, cx| {
            v.active_download = Some(download_fixture(Progress::Writing).0);
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("cancel-download").is_none());
    })
    .unwrap();
}

fn test_state(temp: &tempfile::TempDir) -> Arc<AppState> {
    let paths = AppPaths {
        data_dir: temp.path().to_owned(),
        music_dir: temp.path().join("Music"),
        documents_dir: None,
        portable: true,
    };
    Arc::new(AppState::new(paths, None))
}

#[gpui_kit::test]
fn color_scheme_switches_immediately_and_survives_restart(cx: &mut TestAppContext) {
    use super::ColorScheme::{Modern, Original};
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _entered = runtime.enter();
    let temp = tempfile::tempdir().unwrap();
    let app = test_state(&temp);
    let (handle, view) = test_window(cx, app.clone());
    let initial = app.config.setting();
    assert_eq!(initial.color_scheme, None);
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |v, cx| v.go(Page::Settings, cx));
        window.render_frame(cx);
        for (index, scheme) in [(1usize, Modern), (0, Original), (1, Modern)] {
            window.click(("color-scheme", index), cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).page, Page::Settings);
            assert_eq!(super::palette().accent, super::palette_for(scheme).accent);
            let mut expected = initial.clone();
            expected.color_scheme = Some(scheme);
            assert_eq!(app.config.setting(), expected);
        }
    })
    .unwrap();
    super::apply_scheme(Some(Original));
    let (second, restored) = test_window(cx, test_state(&temp));
    cx.update_window(second.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(restored.read(cx).settings.color_scheme, Some(Modern));
        assert_eq!(super::palette().accent, super::MODERN.accent);
    })
    .unwrap();
}

#[gpui_kit::test]
fn update_policy_and_mirror_are_saved(cx: &mut TestAppContext) {
    use chocolatemusic_lib::config::setting::{DownloadMirror, UpdateMode};
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _entered = runtime.enter();
    let temp = tempfile::tempdir().unwrap();
    let app = test_state(&temp);
    let (handle, view) = test_window(cx, app.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |v, cx| v.go(Page::Settings, cx));
        window.render_frame(cx);
        view.read(cx)
            .page_scroll
            .set_offset(gpui_kit::point(px(0.), px(-2000.)));
        window.render_frame(cx);
        window.click(("update-mode", 1usize), cx);
        window.click(("update-mirror", 2usize), cx);
        assert_eq!(app.config.setting().update_mode, UpdateMode::Notify);
        assert_eq!(app.config.setting().update_mirror, DownloadMirror::GhProxy);
        window.click(("update-mode", 2usize), cx);
        window.click(("update-mirror", 0usize), cx);
        assert_eq!(app.config.setting().update_mode, UpdateMode::Manual);
        assert_eq!(app.config.setting().update_mirror, DownloadMirror::Github);
    })
    .unwrap();
    let reloaded = test_state(&temp);
    assert_eq!(reloaded.config.setting().update_mode, UpdateMode::Manual);
}

fn account() -> super::accounts::AccountEntry {
    super::accounts::AccountEntry {
        source: super::SourceKind::Kugou,
        index: 0,
        uid: "test".into(),
        nickname: "光辉".into(),
        cover: String::new(),
        current: true,
    }
}

fn playlist() -> Page {
    Page::List(Collection::Playlist(Playlist {
        list_id: "test".into(),
        name: "测试歌单".into(),
        ..Default::default()
    }))
}

fn songs() -> SearchResult {
    SearchResult {
        music: (0..50)
            .map(|i| Music {
                id: i.to_string(),
                name: format!("测试曲目 {:02}", i + 1),
                singer: "测试艺人".into(),
                album: "本地测试专辑".into(),
                time: 162000,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn test_window(
    cx: &mut TestAppContext,
    app: Arc<AppState>,
) -> (gpui_kit::WindowHandle<Root>, gpui_kit::Entity<MusicView>) {
    cx.update(gpui_kit::init);
    let mut content = None;
    let handle = cx.open_window(size(px(900.), px(600.)), |window, cx| {
        let view =
            cx.new(|cx| MusicView::new(app, tokio::sync::mpsc::unbounded_channel().1, window, cx));
        content = Some(view.clone());
        Root::new(view, window, cx)
    });
    (handle, content.unwrap())
}

#[gpui_kit::test]
fn search_and_playlist_loading_replace_old_rows(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _entered = runtime.enter();
    let temp = tempfile::tempdir().unwrap();
    let (handle, view) = test_window(cx, test_state(&temp));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("profile", cx);
        assert!(window.find("large-dialog").visible());
        window.click(("login-provider", 2usize), cx);
        window.click("close-form", cx);
        assert!(window.try_find("large-dialog").is_none());
        window.click("liked", cx);
        assert!(window.find("go-login").visible());
        window.click("create-playlist", cx);
        assert!(window.find("new-name").visible());
        window.click("cancel", cx);
        window.click("settings", cx);
        window.click(("quality", 0usize), cx);
        assert!(view.read(cx).motion.settings[0].open());
        window.click("local", cx);
        assert_eq!(view.read(cx).page, Page::Local);
        window.click("query", cx);
        window.input("test", cx);
        window.press("enter", cx);
    })
    .unwrap();
    cx.update_window(handle.into(), |_, window, cx| {
        assert_eq!(view.read(cx).page, Page::Search("test".into()));
        window.render_frame(cx);
        assert!(window.try_find("catalog-loading").is_none());
        assert!(window.find("go-login").visible());
        view.update(cx, |v, _| v.account.current = Some(account()));
        for page in [Page::Search("test".into()), playlist()] {
            view.update(cx, |v, cx| v.go(page, cx));
            window.render_frame(cx);
            let loading = window.find("catalog-loading");
            assert!(loading.visible() && loading.bounds().size.height > px(250.));
            assert!(window.try_find(("track", 0usize)).is_none());
            view.update(cx, |v, cx| {
                v.results.data = Load::Ready(songs());
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("catalog-loading").is_none());
            assert!(window.find(("track", 0usize)).visible());
            window.right_click(("track", 0usize), cx);
            assert!(window.find("添加到歌单").visible());
            window.click("添加到歌单", cx);
            assert!(window.find("large-dialog").visible());
            window.click("close-form", cx);
            if matches!(view.read(cx).page, Page::List(_)) {
                let before = window.find("filter").bounds().top();
                window.scroll(
                    ("track", 0usize),
                    gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-160.))),
                    cx,
                );
                window.render_frame(cx);
                let after = window.find("filter").bounds().top();
                assert!(
                    before - after >= px(100.),
                    "滚动后歌单头部没有收起 {before:?} {after:?}"
                );
            }
            window.click("now-playing", cx);
            assert!(view.read(cx).motion.lyrics.open());
            window.click("large-cover", cx);
            assert!(!view.read(cx).motion.lyrics.open());
            view.update(cx, |v, cx| {
                v.motion.lyrics = Default::default();
                cx.notify();
            });
            window.render_frame(cx);
            window.click("queue", cx);
            assert!(view.read(cx).motion.queue.open());
            view.update(cx, |v, cx| {
                v.motion.queue = Default::default();
                cx.notify();
            });
            view.update(cx, |v, cx| v.refresh(cx));
            window.render_frame(cx);
            assert!(window.find("catalog-loading").visible());
            view.update(cx, |v, cx| {
                v.results.data = Load::Failed("测试失败".into());
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("catalog-loading").is_none());
            window.click("retry", cx);
            assert!(window.find("catalog-loading").visible());
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn lyrics_slider_keeps_thumb_inside_track(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _entered = runtime.enter();
    let temp = tempfile::tempdir().unwrap();
    let (handle, view) = test_window(cx, test_state(&temp));
    cx.update_window(handle.into(), |_, window, cx| {
        for position in [0, 320_000, 159_000] {
            view.update(cx, |v, cx| {
                v.motion.lyrics = super::Tween::fixed(1.);
                v.loaded = true;
                v.audio_event(
                    super::PlayerEvent::Progress {
                        position,
                        duration: 320_000,
                        playing: true,
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            let lyrics = window.within("lyrics-overlay");
            let track = lyrics.find("slider-bar-container").bounds();
            let thumb = lyrics.find(("slider-thumb", 0u32)).bounds();
            assert!(thumb.left() >= track.left() && thumb.right() <= track.right());
            if position == 0 {
                assert_eq!(thumb.left(), track.left());
            } else if position == 320_000 {
                assert_eq!(thumb.right(), track.right());
            } else {
                let expected = track.left() + track.size.width * (159. / 320.);
                assert!((thumb.center().x - expected).abs() <= px(1.));
                let mut target = track.center();
                target.x += track.size.width * 0.25;
                window.drag(thumb.center(), target, cx);
            }
        }
    })
    .unwrap();
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.seek_preview.is_none());
        assert!((v.progress.read(cx).value().start() - 7500.).abs() < 30.);
        // 此测试没有音频后端，跳转未生效时不能把预览时间当作实际位置。
        assert_eq!(v.position, 159_000);
    });
}

#[gpui_kit::test]
fn scrubbing_previews_time_without_moving_lyrics(cx: &mut TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _entered = runtime.enter();
    let temp = tempfile::tempdir().unwrap();
    let (handle, view) = test_window(cx, test_state(&temp));
    let progress = cx.update(|cx| view.read(cx).progress.clone());
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |v, cx| {
            v.motion.lyrics = super::Tween::fixed(1.);
            v.loaded = true;
            v.lyrics = vec![
                (0, "开头".into()),
                (2000, "当前".into()),
                (5000, "下一句".into()),
            ];
            v.audio_event(
                super::PlayerEvent::Progress {
                    position: 4000,
                    duration: 10_000,
                    playing: true,
                },
                window,
                cx,
            );
        });
        window.render_frame(cx);
    })
    .unwrap();
    for fraction in [0.8, 0.1, 0.6] {
        cx.update_window(handle.into(), |_, window, cx| {
            let track = window
                .within("lyrics-overlay")
                .find("slider-bar-container")
                .bounds();
            let mut pointer = track.center();
            pointer.x = track.left() + track.size.width * fraction;
            progress.update(cx, |slider, cx| {
                slider.update_value_by_position(
                    gpui_kit::Axis::Horizontal,
                    pointer,
                    false,
                    window,
                    cx,
                );
            });
        })
        .unwrap();
        cx.update_window(handle.into(), |_, window, cx| {
            view.update(cx, |v, cx| {
                v.audio_event(
                    super::PlayerEvent::Progress {
                        position: 5100,
                        duration: 10_000,
                        playing: true,
                    },
                    window,
                    cx,
                );
                assert_eq!(v.shown_position(), (fraction * 10_000.) as i64);
                assert_eq!(v.position, 4000);
                assert_eq!(v.lyric_index(), 1);
            });
        })
        .unwrap();
    }
    cx.update(|cx| progress.update(cx, |slider, cx| slider.handle_release(cx)));
    cx.update(|cx| {
        let v = view.read(cx);
        assert!(v.seek_preview.is_none());
        assert_eq!(v.shown_position(), v.position);
    });
}

#[cfg(windows)]
fn assert_smooth_progress_tip(window: &mut gpui_kit::Window, image: &image::RgbaImage) {
    let thumb = window
        .within("lyrics-overlay")
        .find(("slider-thumb", 0u32))
        .bounds();
    let scale = image.width() as f32 / f32::from(window.viewport_size().width);
    let pixel = |v| (f32::from(v) * scale).round() as u32;
    // 从填充段向右扫描，白色部分只能保持等厚或逐渐收窄，不能先凹下再凸起。
    let rows = pixel(thumb.top())..pixel(thumb.bottom());
    let start = pixel(thumb.left() - thumb.size.width);
    let white_height = |x| {
        rows.clone()
            .filter(|&y| image.get_pixel(x, y)[1] > 210)
            .count()
    };
    let mut previous = white_height(start);
    assert!(previous >= rows.len() - 1, "缺少白色进度段");
    for x in start + 1..pixel(thumb.right()) {
        let height = white_height(x);
        assert!(height <= previous, "进度条末端在 x={x} 处有凹口");
        previous = height;
    }
}

/// 在 Windows 原生渲染器中检查离屏帧。只读取临时目录中的合成测试数据。
#[cfg(windows)]
#[test]
#[ignore = "需要 Windows 图形设备和 libmpv"]
fn render_native_pages() {
    use gpui_kit::{Bounds, WindowBounds, WindowOptions};
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let _entered = runtime.enter();
    let temp = tempfile::tempdir().unwrap();
    let mut app = test_state(&temp);
    let (sender, events) = tokio::sync::mpsc::unbounded_channel();
    let player = chocolatemusic_lib::audio::Player::new_with(&[("ao", "null")]).unwrap();
    Arc::get_mut(&mut app).unwrap().audio = Some(player.with_events(sender));
    // 合成 10 秒的单声道静音 PCM 波形，验证离线曲库到播放器的完整路径。
    std::fs::create_dir_all(app.paths.music_dir.join("Lyric")).unwrap();
    let mut wav = b"RIFF".to_vec();
    wav.extend(160036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(8000u32.to_le_bytes());
    wav.extend(16000u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(160000u32.to_le_bytes());
    wav.resize(160044, 0);
    let audio = tempfile::NamedTempFile::new_in(temp.path())
        .unwrap()
        .into_temp_path();
    std::fs::write(&audio, wav).unwrap();
    let mut test_cover = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(120, 120, image::Rgb([235_u8, 108, 46]))
        .write_to(&mut test_cover, image::ImageFormat::Png)
        .unwrap();
    let track = Music {
        name: "静音".into(),
        singer: "测试".into(),
        album: "本地测试专辑".into(),
        ..Music::default()
    };
    let lrc = "[00:00.00]本地歌词测试\n[00:05.00]跳转后的歌词";
    let saved = chocolatemusic_lib::download::save_track(
        audio,
        &app.paths.music_dir,
        &track,
        Some(test_cover.get_ref()),
        Some(lrc),
    )
    .unwrap();
    assert!(saved.tagged && saved.cover && saved.sidecar && saved.lyrics);
    let sidecar = app.paths.music_dir.join("Lyric/测试 - 静音.lrc");
    assert_eq!(std::fs::read_to_string(&sidecar).unwrap(), lrc);
    // 模拟只复制音频文件到另一台电脑，以及已有在线封面的旧索引。
    std::fs::remove_file(sidecar).unwrap();
    let library = app.library().unwrap();
    library.scan(&app.paths.music_dir).unwrap();
    library
        .fill_online_meta(
            &saved.path.to_string_lossy(),
            "",
            "data:image/png;base64,AAAA",
        )
        .unwrap();
    let output =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(feature = "modern") {
            "../target/ui-modern"
        } else {
            "../target/ui-original"
        });
    std::fs::create_dir_all(&output).unwrap();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Light, None, cx);
            let options = WindowOptions {
                show: false,
                focus: false,
                titlebar: Some(gpui_kit::TitlebarOptions {
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1120.), px(750.)),
                    cx,
                ))),
                ..Default::default()
            };
            let opening = gpui_kit::open_window(options, cx, move |w, cx| {
                cx.new(|cx| MusicView::new(app, events, w, cx))
            });
            cx.spawn(async move |cx| {
                let (handle, view) = opening.await.unwrap();
                handle
                    .update(cx, |_, win, _| win.resize(size(px(1110.), px(740.))))
                    .unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(180)).await;
                view.update(cx, |v, cx| v.go(Page::Local, cx));
                for _ in 0..60 {
                    if cx.update(|cx| !view.read(cx).tracks().is_empty()) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                // 隐藏窗口不会自行重绘。等待封面读取和图像解码两个异步阶段。
                for _ in 0..12 {
                    handle
                        .update(cx, |_, window, cx| window.render_frame(cx))
                        .unwrap();
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                handle
                    .update(cx, |_, window, cx| {
                        window.render_frame(cx);
                        let bounds = window.find(("track", 0usize)).bounds();
                        let image = window.render_to_image().unwrap();
                        image.save(output.join("local-artwork.png")).unwrap();
                        let scale = image.width() as f32 / f32::from(window.viewport_size().width);
                        let x = ((f32::from(bounds.left()) + 80.) * scale) as u32;
                        let y = (f32::from(bounds.center().y) * scale) as u32;
                        let pixel = image.get_pixel(x, y);
                        assert!(pixel[0] > 215 && pixel[2] < 75, "未使用内嵌封面 {pixel:?}");
                        window.click(("track", 0usize), cx);
                    })
                    .unwrap();
                for _ in 0..100 {
                    if cx.update(|cx| view.read(cx).position > 0) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                view.update(cx, |v, cx| {
                    assert!(
                        v.playing && v.position > 0,
                        "无法播放本地测试文件 {:?}",
                        v.message
                    );
                    assert_eq!(v.lyrics.len(), 2);
                    v.set_lyrics(true, cx);
                });
                tokio::time::sleep(std::time::Duration::from_millis(460)).await;
                handle
                    .update(cx, |_, window, cx| {
                        window.render_frame(cx);
                        let cover = window.find("large-cover");
                        assert!(cover.bounds().size.width >= px(300.));
                        let lyrics = window.within("lyrics-overlay");
                        let track = lyrics.find("slider-bar-container").bounds();
                        let thumb = lyrics.find(("slider-thumb", 0u32)).bounds();
                        let mut target = track.center();
                        target.x += track.size.width * 0.25;
                        assert_eq!(view.read(cx).lyric_index(), 0);
                        window.drag(thumb.center(), target, cx);
                    })
                    .unwrap();
                cx.update(|cx| {
                    let v = view.read(cx);
                    assert!(v.seek_preview.is_none());
                    assert!((v.position - 7500).abs() < 100, "{}", v.position);
                    assert_eq!(v.lyric_index(), 1);
                    assert_eq!(v.motion.previous_lyric, 0);
                });
                handle
                    .update(cx, |_, window, cx| {
                        window.within("lyrics-overlay").click("queue", cx);
                        assert!(view.read(cx).motion.queue.open());
                    })
                    .unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                handle
                    .update(cx, |_, window, cx| {
                        window.render_frame(cx);
                        assert_eq!(window.find("queue-panel").bounds().size.width, px(350.));
                        window.press("escape", cx);
                        assert!(!view.read(cx).motion.queue.open());
                        assert!(view.read(cx).motion.lyrics.open());
                    })
                    .unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                handle
                    .update(cx, |_, window, cx| {
                        window.render_frame(cx);
                        assert!(window.try_find("queue-panel").is_none());
                        window.click("large-cover", cx);
                    })
                    .unwrap();
                tokio::time::sleep(std::time::Duration::from_millis(360)).await;
                handle
                    .update(cx, |_, window, cx| {
                        window.render_frame(cx);
                        assert!(window.try_find("large-cover").is_none());
                        assert_eq!(view.read(cx).page, Page::Local);
                        view.update(cx, |v, cx| v.clear_queue(cx));
                    })
                    .unwrap();
                for (name, page) in [
                    ("home", Page::Home),
                    ("login", Page::Home),
                    ("navidrome", Page::Home),
                    ("search", Page::Search("测试".into())),
                    ("playlist", playlist()),
                    ("tracks", playlist()),
                    ("liked", playlist()),
                    ("account", Page::Accounts),
                    ("create", Page::Home),
                    ("add", playlist()),
                    ("download", playlist()),
                    ("downloading", playlist()),
                    ("unknown-size", playlist()),
                    ("writing-tags", playlist()),
                    ("queue", playlist()),
                    ("lyrics", playlist()),
                    ("options", playlist()),
                    ("expanded", Page::Settings),
                    ("settings", Page::Settings),
                    ("updates", Page::Settings),
                    ("local", Page::Local),
                    ("recommend", Page::Home),
                    ("compact", playlist()),
                ] {
                    if name == "compact" {
                        handle
                            .update(cx, |_, win, _| win.resize(size(px(900.), px(600.))))
                            .unwrap();
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    }
                    handle
                        .update(cx, |_, window, cx| {
                            view.update(cx, |v, cx| {
                                v.local = Load::Ready(vec![]);
                                v.page = page;
                                v.login_open = matches!(name, "login" | "navidrome");
                                v.dialogs = Default::default();
                                v.pending_download = None;
                                v.active_download = None;
                                v.song_menu = None;
                                v.motion = Default::default();
                                v.favorite_id = if name == "liked" {
                                    "test".to_owned()
                                } else {
                                    String::new()
                                };
                                match name {
                                    "navidrome" => {
                                        v.pick_provider(super::SourceKind::Navidrome, cx);
                                        v.motion.provider = super::Tween::fixed(2.);
                                    }
                                    "create" => v.dialogs.create = true,
                                    "add" => v.dialogs.add = Some(songs().music[0].clone()),
                                    "download" => {
                                        v.pending_download = Some((songs().music[0].clone(), 0))
                                    }
                                    "downloading" | "unknown-size" | "writing-tags" => {
                                        v.pending_download = Some((songs().music[0].clone(), 2));
                                        let progress = if name == "writing-tags" {
                                            Progress::Writing
                                        } else {
                                            Progress::Transferring {
                                                received: 21 * 1_048_576,
                                                total: if name == "downloading" {
                                                    32 * 1_048_576
                                                } else {
                                                    0
                                                },
                                                bytes_per_second: 2_500_000,
                                            }
                                        };
                                        v.active_download = Some(download_fixture(progress).0);
                                    }
                                    "options" => {
                                        v.song_menu = Some((
                                            songs().music[0].clone(),
                                            gpui_kit::point(px(446.), px(260.)),
                                        ))
                                    }
                                    "queue" => {
                                        v.queue.replace(songs().music, 0, Default::default(), 0);
                                        v.motion.queue = super::Tween::fixed(1.);
                                    }
                                    "lyrics" => {
                                        v.motion.lyrics = super::Tween::fixed(1.);
                                        v.motion.line = super::Tween::fixed(1.);
                                        v.lyrics = (0..10)
                                            .map(|i| (i * 40_000, format!("测试歌词 {i}")))
                                            .collect();
                                        v.loaded = true;
                                        v.audio_event(
                                            super::PlayerEvent::Progress {
                                                position: 159_000,
                                                duration: 320_000,
                                                playing: false,
                                            },
                                            window,
                                            cx,
                                        );
                                    }
                                    "expanded" => v.motion.settings[0] = super::Tween::fixed(1.),
                                    _ => {}
                                }
                                if name == "search" || name == "recommend" {
                                    v.account.accounts = vec![account()];
                                    v.favorites.insert("0".to_owned());
                                    v.account.current = Some(super::accounts::AccountEntry {
                                        source: super::SourceKind::Kugou,
                                        index: 0,
                                        uid: String::new(),
                                        nickname: "光辉".into(),
                                        cover: String::new(),
                                        current: true,
                                    });
                                    v.playlists = (1..=10)
                                        .map(|i| Playlist {
                                            name: format!("测试歌单 {i}"),
                                            list_id: i.to_string(),
                                            ..Default::default()
                                        })
                                        .collect();
                                    v.home = Load::Ready(super::RecommendList {
                                        playlist: v.playlists.clone(),
                                        music: songs().music,
                                        ..Default::default()
                                    });
                                }
                                v.results.data = if matches!(
                                    name,
                                    "tracks"
                                        | "liked"
                                        | "compact"
                                        | "add"
                                        | "download"
                                        | "downloading"
                                        | "unknown-size"
                                        | "writing-tags"
                                        | "queue"
                                        | "options"
                                        | "lyrics"
                                ) {
                                    Load::Ready(songs())
                                } else {
                                    Load::Loading
                                };
                                cx.notify();
                            });
                            window.render_frame(cx);
                        })
                        .unwrap();
                    tokio::time::sleep(std::time::Duration::from_millis(280)).await;
                    handle
                        .update(cx, |_, window, cx| {
                            window.render_frame(cx);
                            if name == "updates" {
                                view.read(cx)
                                    .page_scroll
                                    .set_offset(gpui_kit::point(px(0.), px(-2000.)));
                                window.render_frame(cx);
                            }
                            let image = window.render_to_image().unwrap();
                            assert!(
                                image.width() >= 900 && image.height() >= 550,
                                "{:?}",
                                image.dimensions()
                            );
                            image.save(output.join(format!("{name}.png"))).unwrap();
                            if name == "settings" {
                                let initial =
                                    usize::from(super::DEFAULT == super::ColorScheme::Modern);
                                window.click(("color-scheme", 1 - initial), cx);
                                window.render_frame(cx);
                                let switched = window.render_to_image().unwrap();
                                switched.save(output.join("theme-switched.png")).unwrap();
                                // 左侧栏远离设置卡片，验证整窗同步重绘。
                                let x = image.width() / 8;
                                let y = image.height() * 35 / 100;
                                assert_ne!(image.get_pixel(x, y), switched.get_pixel(x, y));
                                window.click(("color-scheme", initial), cx);
                                window.render_frame(cx);
                                let restored = window.render_to_image().unwrap();
                                assert_eq!(image.get_pixel(x, y), restored.get_pixel(x, y));
                            }
                            if name == "lyrics" {
                                assert_smooth_progress_tip(window, &image);
                                view.update(cx, |v, cx| v.clear_queue(cx));
                            }
                        })
                        .unwrap();
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    assert!(temp.path().exists());
}
