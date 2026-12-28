use super::*;
use chocolatemusic_lib::download::Progress;
use tokio::sync::{oneshot, watch};

pub(super) struct Download {
    pub progress: watch::Receiver<Progress>,
    pub cancel: Option<oneshot::Sender<()>>,
    pub fill: Tween,
}

fn bytes(value: u64) -> String {
    match value {
        0..1024 => format!("{value} B"),
        1024..1_048_576 => format!("{:.0} KB", value as f64 / 1024.),
        _ => format!("{:.1} MB", value as f64 / 1_048_576.),
    }
}

fn progress_bar(ratio: Option<f32>, cx: &App) -> AnyElement {
    let rail = div()
        .id("download-progress")
        .test_support()
        .w_full()
        .relative()
        .h(px(8.))
        .rounded_full()
        .bg(rgb(palette().track));
    let fill = div().h_full().rounded_full().bg(accent());
    match ratio {
        Some(value) => rail
            .child(fill.w(relative(value.clamp(0., 1.))))
            .into_any_element(),
        None => {
            let indicator = fill.absolute().w(relative(0.3));
            if cx.reduce_motion() {
                rail.child(indicator.left(relative(0.35)))
                    .into_any_element()
            } else {
                rail.child(indicator.with_animation(
                    "transfer",
                    Animation::new(Duration::from_millis(1600)).repeat(),
                    |bar, t| bar.left(relative(0.35 * (1. - (t * std::f32::consts::TAU).cos()))),
                ))
                .into_any_element()
            }
        }
    }
}

impl Download {
    pub(super) fn panel(&self, w: &Window, cx: &Context<MusicView>) -> impl IntoElement + use<> {
        let progress = *self.progress.borrow();
        let (label, detail, speed, ratio) = match progress {
            Progress::Preparing => ("准备下载".into(), "正在获取歌曲地址".into(), None, None),
            Progress::Transferring {
                received,
                total,
                bytes_per_second,
            } => {
                let speed =
                    (bytes_per_second > 0).then(|| format!("{}/s", bytes(bytes_per_second)));
                if total > 0 {
                    let ratio = (received as f64 / total as f64).clamp(0., 1.);
                    let pct = (100. * ratio).floor() as u8;
                    (
                        format!("下载中  {pct}%"),
                        format!("{} / {}", bytes(received), bytes(total)),
                        speed,
                        Some(self.fill.frame(w)),
                    )
                } else {
                    (
                        "下载中".into(),
                        format!("已下载 {}", bytes(received)),
                        speed,
                        None,
                    )
                }
            }
            Progress::Metadata => (
                "音频已下载".into(),
                "正在获取封面和歌词".into(),
                None,
                Some(1.),
            ),
            Progress::Writing => (
                "正在保存".into(),
                "写入歌曲信息、封面和歌词".into(),
                None,
                Some(1.),
            ),
            Progress::Indexing => (
                "正在更新曲库".into(),
                "将歌曲添加到本地下载".into(),
                None,
                Some(1.),
            ),
        };
        column()
            .w_full()
            .mt(px(5.))
            .gap(px(8.))
            .child(
                row()
                    .justify_between()
                    .h(px(22.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(palette().accent[0]))
                            .child(label),
                    )
                    .when(progress.cancellable() && self.cancel.is_some(), |r| {
                        r.child(
                            row()
                                .id("cancel-download")
                                .test_support()
                                .h(px(28.))
                                .pl(px(10.))
                                .text_size(px(14.))
                                .text_color(rgb(palette().secondary))
                                .cursor_pointer()
                                .hover(|s| s.text_color(rgb(palette().heart)))
                                .child("取消下载")
                                .on_click(tap(cx, |v, cx| {
                                    if let Some(task) = v.active_download.as_mut()
                                        && task.progress.borrow().cancellable()
                                        && let Some(cancel) = task.cancel.take()
                                    {
                                        let _ = cancel.send(());
                                        cx.notify();
                                    }
                                })),
                        )
                    }),
            )
            .child(progress_bar(ratio, cx))
            .child(
                row()
                    .justify_between()
                    .child(muted(detail))
                    .when_some(speed, |r, s| r.child(muted(s))),
            )
    }
}

impl MusicView {
    pub(super) fn download(&mut self, music: Music, quality: u8, cx: &mut Context<Self>) {
        if self.active_download.is_some() {
            return;
        }
        let (tx, mut rx) = watch::channel(Progress::Preparing);
        let (cancel, cancelled) = oneshot::channel();
        self.active_download = Some(Download {
            progress: rx.clone(),
            cancel: Some(cancel),
            fill: Tween::default(),
        });
        cx.spawn(async move |weak, cx| {
            while rx.changed().await.is_ok() {
                let progress = *rx.borrow_and_update();
                if weak
                    .update(cx, |view, cx| {
                        if let Some(task) = view.active_download.as_mut()
                            && task.progress.same_channel(&rx)
                        {
                            if let Progress::Transferring {
                                received, total, ..
                            } = progress
                                && total > 0
                            {
                                task.fill
                                    .set(received as f32 / total as f32, 140, Ease::Out, cx);
                            }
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

        let app = self.app.clone();
        job(
            cx,
            async move {
                download::download_with_cancel(
                    move |p| {
                        tx.send_replace(p);
                    },
                    &app,
                    music,
                    Some(quality.into()),
                    async {
                        let _ = cancelled.await;
                    },
                )
                .await
            },
            |this, result, cx| {
                this.active_download = None;
                let status = match result {
                    Ok(download::DownloadOutcome::Downloaded {
                        tagged,
                        cover,
                        lyrics,
                        sidecar,
                        ..
                    }) => {
                        this.pending_download = None;
                        this.scan(false, cx);
                        match (tagged, cover, lyrics, sidecar) {
                            (false, _, _, _) => "下载完成，已保留原音频，标签未写入",
                            (_, _, true, false) => "下载完成，歌词已内嵌，独立歌词保存失败",
                            (_, _, false, true) => "下载完成，歌词仅保存为独立文件",
                            (_, false, false, _) => "下载完成，未获取到封面和歌词",
                            (_, false, _, _) => "下载完成，未获取到封面",
                            (_, _, false, _) => "下载完成，未获取到歌词",
                            _ => "下载完成",
                        }
                        .to_owned()
                    }
                    Ok(download::DownloadOutcome::Exists { .. }) => {
                        this.pending_download = None;
                        "已下载".to_owned()
                    }
                    Ok(download::DownloadOutcome::Cancelled) => return,
                    Err(err) => err,
                };
                this.notice(status, cx);
            },
        );
        cx.notify();
    }
}
