use super::*;
use account::Confirm;

#[derive(Default)]
pub(super) struct Dialogs {
    pub create: bool,
    pub add: Option<Music>,
    pub clear_query: bool,
    pub reset_login: bool,
    submitting: bool,
}

fn spinner() -> AnyElement {
    bi!("arrow-clockwise", 18.)
        .with_animation(
            "spin",
            Animation::new(Duration::from_millis(800)).repeat(),
            |i, t| i.rotate(radians(t * std::f32::consts::TAU)),
        )
        .into_any_element()
}

fn scrim() -> Stateful<Div> {
    row()
        .id("scrim")
        .absolute()
        .inset_0()
        .justify_center()
        .occlude()
        .bg(rgb(palette().overlay).opacity(0.54))
}

pub(super) fn large_dialog(
    title: &'static str,
    content: impl IntoElement,
    busy: bool,
    cx: &Context<MusicView>,
) -> AnyElement {
    scrim()
        .child(
            column()
                .id("large-dialog")
                .test_support()
                .relative()
                .w(px(400.))
                .h(px(500.))
                .pt(px(48.))
                .rounded(px(24.))
                .bg(rgb(palette().background))
                .border_1()
                .border_color(rgb(palette().border))
                .overflow_hidden()
                .child(
                    heading(title)
                        .text_center()
                        .text_color(rgb(palette().normal))
                        .text_size(px(30.)),
                )
                .child(content)
                .child(
                    controls::control("close-form", "关闭窗口", bi!("x-lg", 24.), 48.)
                        .test_support()
                        .absolute()
                        .right(px(4.))
                        .top(px(4.))
                        .text_color(rgb(palette().icon))
                        .when(busy, |s| s.opacity(0.4))
                        .on_click(tap(cx, |v, cx| {
                            if v.login_open {
                                v.close_login(cx)
                            } else {
                                v.dismiss_dialog(cx)
                            }
                        })),
                ),
        )
        .into_any_element()
}

fn menu(
    at: Point<Pixels>,
    items: Vec<AnyElement>,
    w: &Window,
    cx: &Context<MusicView>,
) -> AnyElement {
    let bounds = w.viewport_size();
    let x = at.x.min(bounds.width - px(168.)).max(px(8.));
    let y = (at.y + px(8.))
        .min(bounds.height - px(20. + items.len() as f32 * 40.))
        .max(px(8.));
    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .id("dismiss-menu")
                .absolute()
                .inset_0()
                .occlude()
                .on_any_mouse_down(cx.listener(|v, _, _, cx| {
                    v.song_menu = None;
                    v.menu_list = None;
                    cx.notify();
                })),
        )
        .child(
            column()
                .absolute()
                .left(x)
                .top(y)
                .p(px(6.))
                .w(px(160.))
                .rounded(px(14.))
                .occlude()
                .bg(rgb(palette().background))
                .shadow_md()
                .children(items),
        )
        .into_any_element()
}

fn item(
    label: &'static str,
    icon: Icon,
    f: impl Fn(&mut MusicView, &mut Context<MusicView>) + 'static,
    cx: &Context<MusicView>,
) -> AnyElement {
    row()
        .id(label)
        .test_support()
        .h(px(40.))
        .gap(px(10.))
        .px(px(10.))
        .rounded_lg()
        .cursor_pointer()
        .text_size(px(14.))
        .text_color(rgb(palette().normal))
        .hover(|s| s.bg(rgb(palette().floating)))
        .child(icon)
        .child(label)
        .on_click(tap(cx, move |v, cx| {
            v.song_menu = None;
            v.menu_list = None;
            f(v, cx);
            cx.notify();
        }))
        .into_any_element()
}

impl MusicView {
    pub(super) fn list_options(
        &self,
        p: &Playlist,
        at: Point<Pixels>,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let list = p.clone();
        menu(
            at,
            vec![item(
                "删除歌单",
                bi!("trash", 16.),
                move |v, _| {
                    v.confirm = Some(Confirm::Playlist(list.list_id.clone(), list.name.clone()))
                },
                cx,
            )],
            w,
            cx,
        )
    }

    pub(super) fn song_options(
        &self,
        m: &Music,
        at: Point<Pixels>,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let song = m.clone();
        let next = m.clone();
        let mut choices = vec![
            item(
                "播放",
                bi!("play", 16.),
                move |v, cx| {
                    if let Some(i) = v.tracks().iter().position(|s| s.id == song.id) {
                        v.select(i, cx);
                    }
                },
                cx,
            ),
            item(
                "下一首播放",
                bi!("skip-end", 16.),
                move |v, _| v.queue.insert_next(next.clone()),
                cx,
            ),
        ];
        if let Page::List(Collection::Playlist(list)) = &self.page
            && self.playlists.iter().any(|p| p.list_id == list.list_id)
        {
            let id = list.list_id.clone();
            let song = m.clone();
            choices.push(item(
                "从歌单中删除",
                bi!("trash", 16.),
                move |v, cx| v.edit_list(id.clone(), song.clone(), false, cx),
                cx,
            ));
        }
        if !is_local(m) {
            let liked = self.favorites.contains(&m.id);
            let song = m.clone();
            choices.push(item(
                if liked { "取消收藏" } else { "收藏" },
                if liked {
                    bi!("heart-fill", 16.)
                } else {
                    bi!("heart", 16.)
                },
                move |v, cx| v.favorite(song.clone(), cx),
                cx,
            ));
            if !matches!(self.page, Page::List(Collection::Singer(_))) {
                let artist = Singer {
                    singer: m.singer.clone(),
                    singer_id: m.singer_id.clone(),
                    cover: m.cover.clone(),
                    ..Default::default()
                };
                choices.push(item(
                    "查看艺人",
                    bi!("person", 16.),
                    move |v, cx| v.go(Page::List(Collection::Singer(artist.clone())), cx),
                    cx,
                ));
            }
            if !matches!(self.page, Page::List(Collection::Album(_))) {
                let album = Album {
                    album: m.album.clone(),
                    album_id: m.album_id.clone(),
                    cover: m.cover.clone(),
                    singer: m.singer.clone(),
                    ..Default::default()
                };
                choices.push(item(
                    "查看专辑",
                    bi!("disc", 16.),
                    move |v, cx| v.go(Page::List(Collection::Album(album.clone())), cx),
                    cx,
                ));
            }
            let song = m.clone();
            choices.push(item(
                "添加到歌单",
                bi!("plus-square", 16.),
                move |v, _| v.dialogs.add = Some(song.clone()),
                cx,
            ));
            let song = m.clone();
            choices.push(item(
                "下载",
                bi!("download", 16.),
                move |v, _| {
                    v.pending_download = Some((song.clone(), v.settings.download_quality_tier))
                },
                cx,
            ));
        }
        menu(at, choices, w, cx)
    }

    pub(super) fn dismiss_dialog(&mut self, cx: &mut Context<Self>) {
        if self.dialogs.submitting || self.active_download.is_some() {
            return;
        }
        self.dialogs = Default::default();
        self.pending_download = None;
        cx.notify();
    }

    pub(super) fn open_create(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.dialogs.create = true;
        self.new_list.update(cx, |s, cx| {
            s.set_value("", w, cx);
            s.focus(w, cx);
        });
        cx.notify();
    }

    fn create_list(&mut self, cx: &mut Context<Self>) {
        let name = self.new_list.read(cx).value().trim().to_owned();
        if name.is_empty() || self.dialogs.submitting {
            return;
        }
        self.dialogs.submitting = true;
        let app = self.app.clone();
        let label = name.clone();
        job(
            cx,
            async move { cloud::cloud_create_playlist(&app, name).await },
            move |v, result, cx| {
                v.dialogs.submitting = false;
                if matches!(result, Ok(true)) {
                    v.dialogs.create = false;
                    v.fetch_playlists(cx);
                    v.notice(format!("创建歌单《{label}》成功"), cx);
                } else {
                    v.notice(format!("创建歌单《{label}》失败"), cx);
                }
            },
        );
        cx.notify();
    }

    pub(super) fn create_dialog(&self, cx: &Context<Self>) -> AnyElement {
        let busy = self.dialogs.submitting;
        let enabled = !busy && !self.new_list.read(cx).value().trim().is_empty();
        scrim()
            .child(
                column()
                    .w(px(360.))
                    .rounded(px(24.))
                    .bg(rgb(palette().background))
                    .border_1()
                    .border_color(rgb(palette().border))
                    .pt_4()
                    .px_6()
                    .pb_5()
                    .child(
                        row()
                            .justify_between()
                            .child(heading("新建歌单").text_size(px(22.)))
                            .child(
                                controls::control(
                                    "close-create",
                                    "关闭窗口",
                                    bi!("x-lg", 16.),
                                    32.,
                                )
                                .on_click(tap(cx, Self::dismiss_dialog)),
                            ),
                    )
                    .child(
                        div()
                            .mt_3()
                            .px_4()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(palette().accent[0]))
                            .child(
                                Input::new(&self.new_list)
                                    .id("new-name")
                                    .appearance(false)
                                    .h(px(50.))
                                    .disabled(busy),
                            ),
                    )
                    .child(
                        row()
                            .gap_3()
                            .mt_5()
                            .child(
                                button("cancel", "取消", false)
                                    .bg(rgb(palette().background))
                                    .h(px(44.))
                                    .flex_1()
                                    .rounded_full()
                                    .on_click(tap(cx, Self::dismiss_dialog)),
                            )
                            .child(
                                row()
                                    .id("create")
                                    .test_support()
                                    .h(px(44.))
                                    .flex_1()
                                    .rounded_full()
                                    .justify_center()
                                    .text_color(rgb(palette().white))
                                    .bg(rgb(palette().disabled))
                                    .when(enabled, |s| s.cursor_pointer().bg(accent()))
                                    .child(if busy {
                                        spinner()
                                    } else {
                                        "创建".into_any_element()
                                    })
                                    .on_click(tap(cx, Self::create_list)),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn add_dialog(&self, m: &Music, cx: &Context<Self>) -> AnyElement {
        let mut lists = column()
            .id("choose-playlist")
            .mt(px(10.))
            .flex_1()
            .min_h_0()
            .px_6()
            .py_3()
            .gap(px(5.))
            .overflow_y_scroll();
        if self.playlists.is_empty() {
            lists = lists.child(muted("还没有歌单").text_center());
        }
        for (i, p) in self.playlists.iter().enumerate() {
            let song = m.clone();
            let id = p.list_id.clone();
            lists = lists.child(
                row()
                    .id(("add", i))
                    .gap(px(10.))
                    .h(px(80.))
                    .flex_shrink_0()
                    .px(px(15.))
                    .rounded(px(14.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(palette().floating)))
                    .child(cover(&p.cover, 60., false))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .child(p.name.clone()),
                    )
                    .on_click(tap(cx, move |v, cx| {
                        v.edit_list(id.clone(), song.clone(), true, cx)
                    })),
            );
        }
        large_dialog("添加到歌单", lists, false, cx)
    }

    pub(super) fn download_dialog(
        &self,
        m: &Music,
        tier: u8,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let active = self.active_download.as_ref();
        let mut panel = column().w(px(320.)).gap(px(10.)).child(
            row()
                .gap(px(20.))
                .mb(px(10.))
                .child(cover(&m.cover, 70., false))
                .child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap(px(5.))
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .truncate()
                                .text_size(px(18.))
                                .child(m.name.clone()),
                        )
                        .child(muted(m.singer.clone()).text_size(px(16.))),
                ),
        );
        for (i, label) in ["标准音质", "高品音质", "无损音质"].into_iter().enumerate() {
            panel = panel.child(
                row()
                    .id(("download-tier", i))
                    .test_support()
                    .h(px(50.))
                    .rounded(px(15.))
                    .px(px(15.))
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(palette().normal))
                    .child(div().flex_1().child(label))
                    .when(i as u8 == tier, |s| {
                        s.bg(selected())
                            .text_color(rgb(palette().accent[0]))
                            .child(bi!("check", 16.))
                    })
                    .when(active.is_some() && i as u8 != tier, |s| {
                        s.text_color(rgb(palette().secondary))
                    })
                    .when(active.is_none(), |s| {
                        s.cursor_pointer()
                            .when(i as u8 != tier, |s| {
                                s.hover(|s| s.bg(rgb(palette().floating)))
                            })
                            .on_click(tap(cx, move |v, cx| {
                                if let Some((_, q)) = &mut v.pending_download {
                                    *q = i as u8;
                                }
                                cx.notify();
                            }))
                    }),
            );
        }
        if let Some(task) = active {
            panel = panel.child(task.panel(w, cx));
        } else {
            let start = row()
                .id("download-start")
                .mt(px(10.))
                .h(px(48.))
                .rounded_full()
                .gap_2()
                .justify_center()
                .text_color(rgb(palette().white))
                .text_size(px(18.))
                .font_weight(FontWeight::BOLD)
                .cursor_pointer()
                .bg(accent())
                .child("下载")
                .on_click(tap(cx, |v, cx| {
                    if let Some((m, q)) = v.pending_download.clone() {
                        v.download(m, q, cx);
                    }
                }));
            panel = panel.child(start);
        }
        large_dialog(
            "下载歌曲",
            row().flex_1().justify_center().child(panel),
            active.is_some(),
            cx,
        )
    }

    pub(super) fn confirm_dialog(&self, confirm: &Confirm, cx: &Context<Self>) -> AnyElement {
        let (title, message) = match confirm {
            Confirm::Account(src, _, name) => (
                "删除账号",
                format!("确定要删除 {} 中的 {} 吗？", src.display_name(), name),
            ),
            Confirm::Playlist(_, name) => (
                "删除歌单",
                format!("确定要删除歌单《{name}》吗？删除后不可恢复。"),
            ),
        };
        scrim()
            .on_click(tap(cx, |v, cx| {
                v.confirm = None;
                cx.notify();
            }))
            .child(
                column()
                    .id("confirmation")
                    .occlude()
                    .w(px(360.))
                    .rounded(px(24.))
                    .bg(rgb(palette().background))
                    .px_6()
                    .py_5()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(heading(title).text_size(px(
                        if matches!(confirm, Confirm::Account(..)) {
                            19.
                        } else {
                            22.
                        },
                    )))
                    .child(
                        div()
                            .mt_3()
                            .text_size(px(14.))
                            .text_color(rgb(palette().secondary))
                            .child(message),
                    )
                    .child(
                        row()
                            .gap_3()
                            .mt_5()
                            .child(
                                button("cancel", "取消", false)
                                    .bg(rgb(palette().background))
                                    .rounded_full()
                                    .flex_1()
                                    .h(px(44.))
                                    .on_click(tap(cx, |v, cx| {
                                        v.confirm = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button("delete", "删除", true)
                                    .bg(rgb(palette().heart))
                                    .rounded_full()
                                    .flex_1()
                                    .h(px(44.))
                                    .on_click(tap(cx, Self::confirm_action)),
                            ),
                    ),
            )
            .into_any_element()
    }
}
