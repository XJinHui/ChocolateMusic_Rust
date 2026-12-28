use super::*;
pub(super) mod updates;

pub(super) struct PathEditor {
    pub input: Entity<InputState>,
    pub editing: bool,
    pub error: Option<String>,
    picking: bool,
}

impl PathEditor {
    pub fn new(w: &mut Window, cx: &mut Context<MusicView>) -> Self {
        Self {
            input: input("下载地址", w, cx),
            editing: false,
            error: None,
            picking: false,
        }
    }
}

fn panel() -> Div {
    column()
        .rounded(px(28.))
        .bg(rgb(palette().background))
        .border_1()
        .border_color(rgb(palette().divider))
        .flex_shrink_0()
        .shadow_sm()
}

fn path_action(id: &'static str, label: &'static str, icon: Icon, primary: bool) -> Stateful<Div> {
    row()
        .id(id)
        .h(px(48.))
        .px(px(14.))
        .gap(px(6.))
        .rounded(px(16.))
        .bg(rgb(palette().panel))
        .text_color(rgb(palette().text))
        .text_size(px(14.))
        .cursor_pointer()
        .when(primary, |s| s.bg(accent()).text_color(rgb(palette().white)))
        .hover(|s| s.opacity(0.78))
        .child(icon)
        .child(label)
}

fn head(icon: Icon, title: &'static str, desc: &'static str) -> Div {
    row()
        .px(px(22.))
        .pt(px(20.))
        .pb(px(16.))
        .gap(px(12.))
        .child(
            row()
                .size(px(38.))
                .rounded(px(12.))
                .justify_center()
                .bg(rgb(palette().selection))
                .child(icon.text_color(rgb(palette().accent[0]))),
        )
        .child(
            column()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(16.))
                        .child(title),
                )
                .child(
                    muted(desc)
                        .text_size(px(12.5))
                        .text_color(rgb(palette().muted)),
                ),
        )
}

const LABELS: [&str; 3] = ["标准音质", "高品音质", "无损音质"];
const DETAILS: [[&str; 3]; 2] = [
    [
        "128 kbps，体积最小，网络不佳时更流畅",
        "320 kbps，音质与流量的平衡之选",
        "FLAC 无损，保留录音全部细节，流量消耗最大",
    ],
    [
        "128 kbps，占用磁盘空间最小",
        "320 kbps，日常下载的推荐选择",
        "FLAC 无损，适合长期收藏与本地回放",
    ],
];

impl MusicView {
    fn set_scheme(&mut self, scheme: ColorScheme, cx: &mut Context<Self>) {
        if self.settings.color_scheme == Some(scheme) {
            return;
        }
        let mut next = self.settings.clone();
        next.color_scheme = Some(scheme);
        match setting::setting_update(&self.app, next) {
            Ok(saved) => {
                self.settings = saved;
                apply_scheme(self.settings.color_scheme);
                cx.notify();
            }
            Err(error) => self.notice(error, cx),
        }
    }

    fn appearance(&self, cx: &Context<Self>) -> Div {
        let current = self.settings.color_scheme.unwrap_or(DEFAULT);
        let choices = [
            (ColorScheme::Original, "原版灰白蓝"),
            (ColorScheme::Modern, "蓝紫"),
        ];
        panel().child(
            head(bi!("palette", 19.), "界面配色", "切换后立即生效").children(
                choices.into_iter().enumerate().map(|(i, (scheme, title))| {
                    let colors = palette_for(scheme);
                    let active = current == scheme;
                    row()
                        .id(("color-scheme", i))
                        .test_support()
                        .w(px(158.))
                        .h(px(46.))
                        .px(px(12.))
                        .gap(px(9.))
                        .rounded(px(15.))
                        .border_1()
                        .border_color(rgb(palette().divider))
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .when(active, |s| {
                            s.bg(selected())
                                .border_color(rgb(palette().selection_line))
                                .text_color(rgb(palette().accent[0]))
                        })
                        .hover(|s| s.border_color(rgb(palette().accent[0])))
                        .child(
                            row().children(
                                [colors.track, colors.progress, colors.accent[1]]
                                    .into_iter()
                                    .enumerate()
                                    .map(|(index, color)| {
                                        div()
                                            .size(px(16.))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(rgb(palette().background))
                                            .bg(rgb(color))
                                            .when(index > 0, |s| s.ml(px(-6.)))
                                    }),
                            ),
                        )
                        .child(div().flex_1().child(title))
                        .when(active, |s| s.child(bi!("check-lg", 15.)))
                        .on_click(tap(cx, move |view, cx| view.set_scheme(scheme, cx)))
                }),
            ),
        )
    }

    fn quality(&self, n: usize, window: &Window, cx: &Context<Self>) -> AnyElement {
        let (title, desc, icon, tier) = if n == 0 {
            (
                "音质等级",
                "在线播放时优先请求的音质，音源不支持时会自动降级",
                bi!("music-note-beamed", 18.),
                self.settings.quality_tier,
            )
        } else {
            (
                "下载音质等级",
                "下载歌曲时使用的音质，影响文件体积与音质",
                bi!("download", 18.),
                self.settings.download_quality_tier,
            )
        };
        let t = self.motion.settings[n].frame(window);
        let header = head(icon, title, desc)
            .id(("quality", n))
            .test_support()
            .cursor_pointer()
            .child(
                div()
                    .rounded(px(12.))
                    .bg(rgb(palette().selection))
                    .text_color(rgb(palette().accent[0]))
                    .px(px(11.))
                    .py(px(5.))
                    .text_size(px(12.))
                    .child(LABELS[tier as usize]),
            )
            .child(
                bi!("chevron-down", 15.)
                    .rotate(radians(t * std::f32::consts::PI))
                    .text_color(rgb(palette().muted)),
            )
            .on_click(tap(cx, move |v, cx| {
                let value = if v.motion.settings[n].open() { 0. } else { 1. };
                v.motion.settings[n].set(value, 180, Ease::Out, cx);
                cx.notify();
            }));
        let mut card = panel().child(header);
        if t > 0. {
            let mut list = column()
                .h(px(253.))
                .flex_shrink_0()
                .px(px(14.))
                .child(div().h_px().bg(rgb(palette().divider)).mb(px(10.)));
            for (i, label) in LABELS.iter().copied().enumerate() {
                let active = i == tier as usize;
                let mark = row()
                    .size(px(22.))
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(palette().outline))
                    .when(active, |s| {
                        s.bg(rgb(palette().accent[0]))
                            .border_color(rgb(palette().accent[0]))
                            .child(bi!("check-lg", 14.).text_color(rgb(palette().white)))
                    });
                let option = row()
                    .id(("quality-option", n * 3 + i))
                    .test_support()
                    .mx(px(8.))
                    .my(px(5.))
                    .px_4()
                    .h(px(66.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .rounded(px(18.))
                    .border_1()
                    .border_color(transparent_black())
                    .when(active, |s| {
                        s.bg(rgb(palette().selection))
                            .border_color(rgb(palette().selection_line))
                            .text_color(rgb(palette().accent[0]))
                    })
                    .when(!active, |s| s.hover(|s| s.bg(rgb(palette().floating))))
                    .child(
                        column()
                            .flex_1()
                            .gap_1()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                            .child(
                                muted(DETAILS[n][i])
                                    .text_color(rgb(palette().muted))
                                    .text_size(px(12.5)),
                            ),
                    )
                    .child(mark)
                    .on_click(tap(cx, move |v, cx| {
                        if n == 0 {
                            v.settings.quality_tier = i as u8;
                        } else {
                            v.settings.download_quality_tier = i as u8;
                        }
                        v.motion.settings[n].set(0., 180, Ease::Out, cx);
                        v.save_settings(cx);
                    }));
                list = list.child(option);
            }
            card = card.child(column().h(px(253. * t)).overflow_hidden().child(list));
        }
        card.into_any_element()
    }

    fn pick_folder(&mut self, cx: &mut Context<Self>) {
        if self.path_editor.picking {
            return;
        }
        self.path_editor.picking = true;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择文件夹".into()),
        });
        cx.spawn(async move |weak, cx| {
            let result = chosen.await;
            let _ = weak.update_in(cx, |v, w, cx| {
                v.path_editor.picking = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            v.apply_folder(path.display().to_string(), cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        v.edit_path(w, cx);
                        v.notice("打不开系统目录选择器，请手动输入路径", cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn current_dir(&self) -> String {
        if self.settings.download_path.is_empty() {
            self.app.paths.music_dir.display().to_string()
        } else {
            self.settings.download_path.clone()
        }
    }

    fn edit_path(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let path = self.current_dir();
        self.path_editor.editing = true;
        self.path_editor.error = None;
        self.path_editor.input.update(cx, |s, cx| {
            s.set_value(path, w, cx);
            s.focus(w, cx);
        });
        cx.notify();
    }

    pub(super) fn apply_typed(&mut self, cx: &mut Context<Self>) {
        let path = self.path_editor.input.read(cx).value().trim().to_owned();
        if !std::path::Path::new(&path).is_absolute() {
            self.path_editor.error = Some("请输入完整的绝对路径".to_owned());
            cx.notify();
            return;
        }
        self.apply_folder(path, cx);
    }

    fn apply_folder(&mut self, path: String, cx: &mut Context<Self>) {
        if self.active_download.is_some() {
            self.notice("请等待歌曲下载完成", cx);
            return;
        }
        match setting::setting_apply_download_path(&self.app, path) {
            Ok(_) => {
                self.path_editor.editing = false;
                self.path_editor.error = None;
                self.settings = setting::setting_get(&self.app);
                self.scan(false, cx);
                self.notice("已更改音乐与下载目录", cx);
            }
            Err(e) if self.path_editor.editing => self.path_editor.error = Some(e),
            Err(e) => self.notice(e, cx),
        }
        cx.notify();
    }

    fn folder_card(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let editing = self.path_editor.editing;
        let default = self.settings.download_path.is_empty();
        let mut path = row()
            .h(px(48.))
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(palette().outline))
            .px_4()
            .gap(px(10.))
            .child(bi!("folder2-open", 16.).text_color(rgb(palette().muted)));
        let mut actions = row().gap(px(12.)).flex_shrink_0();
        if editing {
            path = path.child(
                div()
                    .flex_1()
                    .child(Input::new(&self.path_editor.input).appearance(false)),
            );
            actions = actions
                .child(
                    path_action("apply-path", "保存", bi!("check2", 16.), true)
                        .h(px(48.))
                        .on_click(tap(cx, Self::apply_typed)),
                )
                .child(
                    path_action("cancel-path", "取消", bi!("x-lg", 16.), false)
                        .h(px(48.))
                        .on_click(tap(cx, |v, cx| {
                            v.path_editor.editing = false;
                            v.path_editor.error = None;
                            cx.notify();
                        })),
                );
        } else {
            path = path
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.))
                        .child(self.current_dir()),
                )
                .when(default, |s| {
                    s.child(
                        muted("默认")
                            .text_color(rgb(palette().accent[0]))
                            .bg(rgb(palette().selection))
                            .rounded(px(10.))
                            .px_2(),
                    )
                });
            actions = actions
                .child(
                    path_action("pick", "更改", bi!("folder2-open", 16.), false)
                        .h(px(48.))
                        .rounded(px(16.))
                        .on_click(tap(cx, Self::pick_folder)),
                )
                .child(
                    path_action(
                        "reset",
                        "恢复默认",
                        bi!("arrow-counterclockwise", 16.),
                        false,
                    )
                    .h(px(48.))
                    .rounded(px(16.))
                    .when(default, |s| s.opacity(0.5))
                    .on_click(tap(cx, move |v, cx| {
                        if !default {
                            v.apply_folder(String::new(), cx)
                        }
                    })),
                );
        }
        let field = path
            .id("path")
            .on_click(cx.listener(move |v, e: &ClickEvent, w, cx| {
                if !editing && e.click_count() == 2 {
                    v.edit_path(w, cx);
                }
            }));
        let controls = if narrow {
            column().gap_3().child(field).child(actions)
        } else {
            row()
                .gap_3()
                .child(div().min_w_0().flex_1().child(field))
                .child(actions)
        };
        panel().child(head(bi!("folder",18.),"下载地址","歌曲文件的保存位置"))
            .child(div().h_px().bg(rgb(palette().divider)))
            .child(column().px(px(22.)).pt(px(16.)).pb(px(20.)).gap(px(10.)).child(controls)
                .when_some(self.path_editor.error.as_ref(),|s,e|s.child(muted(e.clone()).text_color(rgb(palette().heart))))
                .child(div().text_size(px(12.5)).text_color(rgb(palette().muted)).child(if editing{
                    r"填绝对路径，例如 D:\Music；目录不存在时会自动创建。"
                }else{"下载时将歌曲信息、封面和歌词写入音频文件，同时在 Lyric 目录保存独立的 .lrc 歌词。"})))
    }

    pub(super) fn settings_page(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        column()
            .id("settings-page")
            .track_scroll(&self.page_scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(1291.))
            .mx_auto()
            .px_2()
            .pt(px(20.))
            .pb(px(44.))
            .overflow_y_scroll()
            .gap(px(20.))
            .text_color(rgb(palette().text))
            .child(
                column()
                    .gap(px(6.))
                    .mb_2()
                    .child(heading("设置").text_size(px(32.)))
                    .child(
                        muted("调整配色、播放、下载与更新偏好")
                            .text_color(rgb(palette().muted))
                            .text_size(px(14.)),
                    ),
            )
            .child(self.appearance(cx))
            .child(self.quality(0, w, cx))
            .child(self.quality(1, w, cx))
            .child(self.folder_card(w.viewport_size().width < px(890.), cx))
            .child(self.update_card(cx))
            .into_any_element()
    }
}
