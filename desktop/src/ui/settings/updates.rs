use super::*;
use chocolatemusic_lib::{
    config::setting::{DownloadMirror, UpdateMode},
    update::{self, Update},
};

#[derive(Default)]
pub(in crate::ui) enum Updates {
    #[default]
    Idle,
    Checking,
    Current,
    Available(Update),
    Downloading(u8),
    Ready(String),
    Error(String),
}

impl Updates {
    fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading(_))
    }

    fn label(&self) -> String {
        match self {
            Self::Idle => "从 GitHub Releases 获取稳定版".into(),
            Self::Checking => "正在查询 GitHub…".into(),
            Self::Current => "已是最新稳定版".into(),
            Self::Available(next) => format!("发现新版本 v{}", next.version),
            Self::Downloading(pct) => format!("正在下载更新  {pct}%"),
            Self::Ready(version) => format!("v{version} 已校验，退出时自动安装"),
            Self::Error(message) => message.clone(),
        }
    }
}

fn choices<T: Copy + PartialEq + 'static>(
    label: &'static str,
    group: &'static str,
    options: [(T, &'static str); 3],
    current: T,
    enabled: bool,
    change: fn(&mut MusicView, T, &mut Context<MusicView>),
    cx: &Context<MusicView>,
) -> Div {
    row()
        .gap_3()
        .child(
            div()
                .w(px(78.))
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        )
        .child(
            row()
                .flex_1()
                .p(px(4.))
                .rounded(px(15.))
                .bg(rgb(palette().panel))
                .children(options.into_iter().enumerate().map(|(i, (value, text))| {
                    row()
                        .id((group, i))
                        .test_support()
                        .h(px(34.))
                        .flex_1()
                        .min_w_0()
                        .justify_center()
                        .rounded(px(12.))
                        .text_size(px(13.))
                        .text_color(rgb(palette().secondary))
                        .when(current == value, |s| {
                            s.bg(rgb(palette().background))
                                .text_color(rgb(palette().accent[0]))
                                .font_weight(FontWeight::SEMIBOLD)
                        })
                        .when(enabled, |s| {
                            s.cursor_pointer()
                                .hover(|s| s.text_color(rgb(palette().accent[0])))
                                .on_click(tap(cx, move |v, cx| change(v, value, cx)))
                        })
                        .when(!enabled, |s| s.opacity(0.6))
                        .child(text)
                })),
        )
}

impl MusicView {
    pub(in crate::ui) fn schedule_updates(&mut self, cx: &mut Context<Self>) {
        if !update::can_install() || cfg!(test) {
            return;
        }
        if std::env::current_exe()
            .ok()
            .and_then(|p| {
                p.parent()
                    .map(|d| d.join("ChocolateMusic-update-error.log"))
            })
            .is_some_and(|p| p.is_file())
        {
            self.updates = Updates::Error("上次安装失败，请手动检查更新".into());
            self.notice("上次更新未完成，请在设置中重试", cx);
            return;
        }
        cx.spawn(async move |weak, cx| {
            tokio::time::sleep(Duration::from_secs(6)).await;
            loop {
                if weak
                    .update(cx, |view, cx| {
                        if view.settings.update_mode != UpdateMode::Manual {
                            view.check_version(false, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
            }
        })
        .detach();
    }

    fn check_version(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.updates.busy() || matches!(self.updates, Updates::Ready(_)) {
            return;
        }
        self.updates = Updates::Checking;
        cx.notify();
        job(cx, update::check(), move |view, result, cx| match result {
            Ok(Some(next))
                if view.settings.update_mode == UpdateMode::Automatic && update::can_install() =>
            {
                view.prepare_update(next, cx);
            }
            Ok(Some(next)) => {
                if !manual {
                    view.notice(format!("发现新版本 v{}，可在设置中更新", next.version), cx);
                }
                view.updates = Updates::Available(next);
            }
            Ok(None) => view.updates = Updates::Current,
            Err(err) => view.updates = Updates::Error(err),
        });
    }

    fn prepare_update(&mut self, next: Update, cx: &mut Context<Self>) {
        let version = next.version.to_string();
        let mirror = self.settings.update_mirror;
        self.updates = Updates::Downloading(0);
        let (tx, mut rx) = tokio::sync::watch::channel(0);
        cx.spawn(async move |weak, cx| {
            while rx.changed().await.is_ok() {
                let pct = *rx.borrow_and_update();
                if weak
                    .update(cx, |view, cx| {
                        if let Updates::Downloading(value) = &mut view.updates {
                            *value = pct;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        job(
            cx,
            update::prepare(next, mirror, move |pct| {
                tx.send_replace(pct);
            }),
            move |view, result, cx| match result {
                Ok(prepared) => {
                    *view.app.pending_update.lock().unwrap() = Some(prepared);
                    view.updates = Updates::Ready(version);
                    view.notice("更新已就绪，退出播放器后自动安装", cx);
                }
                Err(err) => view.updates = Updates::Error(err),
            },
        );
        cx.notify();
    }

    fn update_action(&mut self, cx: &mut Context<Self>) {
        match &self.updates {
            Updates::Available(next) => {
                if update::can_install() {
                    self.prepare_update(next.clone(), cx);
                } else {
                    cx.open_url(update::RELEASES);
                }
            }
            Updates::Ready(_) => {
                if self.active_download.is_some() {
                    self.notice("请等待歌曲下载完成", cx);
                    return;
                }
                let pending = self.app.pending_update.lock().unwrap().take();
                if let Some(package) = pending {
                    match package.launch(true) {
                        Ok(()) => cx.quit(),
                        Err(err) => self.updates = Updates::Error(err),
                    }
                }
                cx.notify();
            }
            _ => self.check_version(true, cx),
        }
    }

    pub(super) fn update_card(&self, cx: &Context<Self>) -> Div {
        let idle = !self.updates.busy();
        let ready = matches!(self.updates, Updates::Ready(_));
        let label = match &self.updates {
            Updates::Checking => "检查中",
            Updates::Downloading(_) => "下载中",
            Updates::Available(_) if !update::can_install() => "查看发布页",
            Updates::Available(_) => "下载更新",
            Updates::Ready(_) => "立即重启",
            _ => "检查更新",
        };
        let header = head(
            bi!("arrow-clockwise", 18.),
            "软件更新",
            concat!("当前版本 v", env!("CARGO_PKG_VERSION")),
        )
        .child(
            button("check-version", label, true)
                .when(idle, |s| s.on_click(tap(cx, Self::update_action)))
                .when(!idle, |s| s.opacity(0.55)),
        );
        panel()
            .child(header)
            .child(div().h_px().bg(rgb(palette().divider)))
            .child(
                column()
                    .px(px(22.))
                    .py_4()
                    .gap_3()
                    .child(
                        row()
                            .justify_between()
                            .gap_2()
                            .child(
                                muted(self.updates.label())
                                    .flex_1()
                                    .text_size(px(14.))
                                    .text_color(rgb(
                                        if matches!(self.updates, Updates::Error(_)) {
                                            palette().heart
                                        } else {
                                            palette().music_name
                                        },
                                    )),
                            )
                            .child(
                                row()
                                    .id("release-notes")
                                    .text_size(px(13.))
                                    .cursor_pointer()
                                    .text_color(rgb(palette().accent[0]))
                                    .child("版本记录")
                                    .on_click(tap(cx, |_, cx| cx.open_url(update::RELEASES))),
                            ),
                    )
                    .when_some(
                        match self.updates {
                            Updates::Downloading(pct) => Some(pct),
                            _ => None,
                        },
                        |s, pct| {
                            s.child(
                                div()
                                    .rounded_full()
                                    .h(px(5.))
                                    .bg(rgb(palette().track))
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(pct as f32 / 100.))
                                            .rounded_full()
                                            .bg(accent()),
                                    ),
                            )
                        },
                    )
                    .child(choices(
                        "更新方式",
                        "update-mode",
                        [
                            (UpdateMode::Automatic, "自动更新"),
                            (UpdateMode::Notify, "仅提醒"),
                            (UpdateMode::Manual, "手动检查"),
                        ],
                        self.settings.update_mode,
                        idle,
                        |v, mode, cx| {
                            if v.settings.update_mode == mode {
                                return;
                            }
                            v.settings.update_mode = mode;
                            v.save_settings(cx);
                            if matches!(v.updates, Updates::Ready(_))
                                && mode != UpdateMode::Automatic
                            {
                                v.app.pending_update.lock().unwrap().take();
                                v.updates = Updates::Idle;
                            }
                            if mode == UpdateMode::Automatic && update::can_install() {
                                v.check_version(true, cx);
                            }
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(choices(
                        "下载来源",
                        "update-mirror",
                        [
                            (DownloadMirror::Github, "GitHub 直连"),
                            (DownloadMirror::Ghfast, "ghfast.top"),
                            (DownloadMirror::GhProxy, "gh-proxy.com"),
                        ],
                        self.settings.update_mirror,
                        idle && !ready,
                        |v, mirror, cx| {
                            v.settings.update_mirror = mirror;
                            v.save_settings(cx);
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(palette().muted))
                            .child(
                                "自动更新会在退出时安装。镜像仅用于下载更新包，校验值来自 GitHub。",
                            ),
                    ),
            )
    }
}
