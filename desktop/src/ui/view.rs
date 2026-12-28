use super::*;

fn nav(
    id: &'static str,
    name: &'static str,
    glyph: Icon,
    active: bool,
) -> base::ObservedElement<Stateful<Div>> {
    row()
        .id(id)
        .test_support()
        .h(px(50.))
        .px(px(10.))
        .gap(px(10.))
        .rounded(px(13.5))
        .flex_shrink_0()
        .cursor_pointer()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(16.))
        .text_color(rgb(palette().normal))
        .when(active, |s| {
            s.bg(selected()).text_color(rgb(palette().accent[0]))
        })
        .when(!active, |s| s.hover(|s| s.bg(rgb(palette().floating))))
        .child(glyph)
        .child(name)
}

fn circle(id: &'static str, glyph: Icon, dark: bool) -> Stateful<Div> {
    row()
        .id(id)
        .justify_center()
        .size(px(30.))
        .rounded_full()
        .cursor_pointer()
        .when(!dark, |s| s.bg(rgb(palette().panel)))
        .text_color(rgb(if dark {
            palette().white
        } else {
            palette().icon
        }))
        .hover(move |s| {
            if id == "close" {
                s.bg(rgb(palette().heart)).text_color(rgb(palette().white))
            } else if dark {
                s.bg(rgb(palette().panel).opacity(0.33))
            } else {
                s.bg(rgb(palette().floating))
            }
        })
        .child(glyph)
}

pub(super) fn window_buttons(w: &Window, dark: bool) -> Div {
    row()
        .gap(px(5.))
        .child(
            circle("minimize", bi!("dash-lg", 14.), dark).on_click(|_, w, _| w.minimize_window()),
        )
        .child(
            circle(
                "maximize",
                if w.is_maximized() {
                    bi!("copy", 14.)
                } else {
                    bi!("square", 14.)
                },
                dark,
            )
            .on_click(|_, w, _| w.zoom_window()),
        )
        .child(circle("close", bi!("x-lg", 14.), dark).on_click(|_, w, _| w.remove_window()))
}

impl MusicView {
    fn open_favorites(&mut self, cx: &mut Context<Self>) {
        let id = if self.favorite_id.is_empty() {
            "starred"
        } else {
            &self.favorite_id
        };
        let list = self
            .playlists
            .iter()
            .find(|p| p.list_id == id)
            .cloned()
            .unwrap_or_else(|| Playlist {
                list_id: id.into(),
                name: "我喜欢".into(),
                ..Default::default()
            });
        self.go(Page::List(Collection::Playlist(list)), cx);
    }

    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let mut profile = row()
            .id("profile")
            .test_support()
            .gap(px(10.))
            .px(px(10.))
            .h(px(60.))
            .flex_shrink_0()
            .rounded(px(20.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(palette().disabled)))
            .on_click(tap(cx, |v, cx| {
                if v.account.accounts.is_empty() {
                    v.open_login(cx)
                } else {
                    v.go(Page::Accounts, cx)
                }
            }));
        if let Some(a) = &self.account.current {
            profile = profile.child(account::avatar(a, 40.)).child(
                column()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .child(a.nickname.clone()),
                    )
                    .child(muted(format!("来自 {}", a.source.display_name())).text_size(px(12.))),
            );
        } else {
            profile = profile
                .justify_center()
                .text_size(px(18.))
                .font_weight(FontWeight::BOLD)
                .child("未登录");
        }
        let mut lists = column()
            .id("playlists")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(5.));
        if self.playlists.iter().all(|p| p.list_id == self.favorite_id) {
            lists = lists.child(muted("还没有歌单").pl(px(10.)).text_size(px(12.)));
        }
        for (i, p) in self.playlists.iter().enumerate() {
            if p.list_id == self.favorite_id {
                continue;
            }
            let list = Collection::Playlist(p.clone());
            let item = p.clone();
            let active = matches!(&self.page,Page::List(selected) if selected.key()==list.key());
            lists = lists.child(
                row()
                    .id(("playlist", i))
                    .test_support()
                    .gap(px(10.))
                    .h(px(60.))
                    .px(px(15.))
                    .flex_shrink_0()
                    .rounded(px(14.))
                    .cursor_pointer()
                    .text_color(rgb(palette().normal))
                    .when(!active, |s| s.hover(|s| s.bg(rgb(palette().floating))))
                    .when(active, |s| {
                        s.bg(selected()).text_color(rgb(palette().accent[0]))
                    })
                    .child(cover(&p.cover, 40., false))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .child(p.name.clone()),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            v.menu_list = Some((item.clone(), e.position));
                            cx.notify();
                        }),
                    )
                    .on_click(tap(cx, move |v, cx| v.go(Page::List(list.clone()), cx))),
            );
        }
        let home = self.page == Page::Home;
        let liked = matches!(&self.page,Page::List(Collection::Playlist(p)) if p.list_id==self.favorite_id||p.list_id=="starred");
        let local = self.page == Page::Local;
        let navigation = column()
            .gap(px(5.))
            .flex_shrink_0()
            .child(
                nav(
                    "home",
                    "推荐",
                    if home {
                        bi!("house-door-fill", 20.)
                    } else {
                        bi!("house-door", 20.)
                    },
                    home,
                )
                .on_click(tap(cx, |v, cx| v.go(Page::Home, cx))),
            )
            .child(
                nav(
                    "liked",
                    "我喜欢",
                    if liked {
                        bi!("heart-fill", 20.)
                    } else {
                        bi!("heart", 20.)
                    },
                    liked,
                )
                .on_click(tap(cx, Self::open_favorites)),
            )
            .child(
                nav(
                    "local",
                    "本地下载",
                    if local {
                        bi!("arrow-down-square-fill", 20.)
                    } else {
                        bi!("arrow-down-square", 20.)
                    },
                    local,
                )
                .on_click(tap(cx, |v, cx| v.go(Page::Local, cx))),
            );
        column()
            .w(px(200.))
            .h_full()
            .flex_shrink_0()
            .bg(blend(175., palette().sidebar[0], palette().sidebar[1]))
            .rounded(px(15.))
            .p(px(10.))
            .gap(px(10.))
            .child(profile)
            .child(navigation)
            .child(
                row()
                    .mt(px(30.))
                    .px(px(5.))
                    .justify_between()
                    .text_color(rgb(palette().icon))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .child("我的歌单"),
                    )
                    .child(
                        controls::control("create-playlist", "新建歌单", bi!("plus", 25.), 25.)
                            .test_support()
                            .on_click(cx.listener(|v, _, w, cx| v.open_create(w, cx))),
                    ),
            )
            .child(lists)
    }

    fn toolbar(&self, window: &Window, cx: &Context<Self>) -> Div {
        row()
            .h(px(30.))
            .flex_shrink_0()
            .child(
                div()
                    .w(px(50.))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                row()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .bg(rgb(palette().panel))
                    .rounded_full()
                    .pr(px(5.))
                    .child(
                        controls::control("search", "搜索", bi!("search", 16.), 30.)
                            .w(px(34.))
                            .text_color(rgb(palette().icon))
                            .on_click(tap(cx, Self::search)),
                    )
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&self.query)
                                .id("query")
                                .aria_label("搜索音乐")
                                .h(px(30.))
                                .appearance(false),
                        ),
                    ),
            )
            .child(
                circle("settings", bi!("gear", 20.), false)
                    .test_support()
                    .ml(px(10.))
                    .on_click(tap(cx, |v, cx| v.go(Page::Settings, cx))),
            )
            .child(
                div()
                    .w(px(50.))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .when(cfg!(windows), |s| s.child(window_buttons(window, false)))
    }

    fn escape(&mut self, cx: &mut Context<Self>) {
        if self.confirm.take().is_some()
            || self.song_menu.take().is_some()
            || self.menu_list.take().is_some()
        {
            cx.notify();
            return;
        }
        if self.dialogs.create || self.dialogs.add.is_some() || self.pending_download.is_some() {
            self.dismiss_dialog(cx);
        } else if self.login_open {
            self.close_login(cx);
        } else if self.motion.queue.open() {
            self.close_queue(cx);
        } else if self.motion.lyrics.open() {
            self.set_lyrics(false, cx);
        }
        cx.notify();
    }
}

impl Render for MusicView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        apply_scheme(self.settings.color_scheme);
        if !self.loaded && self.progress.read(cx).value().start() != 0. {
            self.progress.update(cx, |s, cx| s.set_value(0., w, cx));
        }
        if self.reset_filter {
            self.reset_filter = false;
            self.focus.focus(w, cx);
            if !self.filter.read(cx).value().is_empty() {
                self.filter.update(cx, |s, cx| s.set_value("", w, cx));
            }
        }
        if self.dialogs.reset_login {
            self.dialogs.reset_login = false;
            self.form = account::LoginForm::new(w, cx);
            self.focus.focus(w, cx);
        }
        if self.dialogs.clear_query {
            self.dialogs.clear_query = false;
            self.query.update(cx, |s, cx| s.set_value("", w, cx));
        }
        let content = match self.page {
            Page::Accounts => self.accounts_page(w, cx),
            Page::Settings => self.settings_page(w, cx),
            _ => self.catalog(w, cx),
        };
        let scrolling_page = matches!(
            self.page,
            Page::Home | Page::Search(_) | Page::Settings | Page::Accounts
        );
        let main = column()
            .min_w_0()
            .flex_1()
            .h_full()
            .gap(px(10.))
            .child(self.toolbar(w, cx))
            .child(
                column()
                    .relative()
                    .min_h_0()
                    .flex_1()
                    .px(px(20.))
                    .pt(px(10.))
                    .overflow_hidden()
                    .child(content)
                    .when(scrolling_page, |s| {
                        s.child(edge_fade(&self.page_scroll, true))
                    }),
            )
            .child(self.controls(w, cx));
        let mut root = row()
            .size_full()
            .relative()
            .bg(rgb(palette().background))
            .text_color(rgb(palette().music_name))
            .text_size(px(15.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, w, cx| {
                if e.is_held || e.keystroke.modifiers != Modifiers::default() {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "escape" => v.escape(cx),
                    "space"
                        if v.focus.is_focused(w)
                            && !v.login_open
                            && v.confirm.is_none()
                            && !v.dialogs.create =>
                    {
                        v.toggle(cx)
                    }
                    _ => {}
                }
            }))
            .child(
                row()
                    .size_full()
                    .p(px(10.))
                    .gap(px(10.))
                    .items_stretch()
                    .child(self.sidebar(cx))
                    .child(main),
            );
        if self.motion.lyrics.open() || self.motion.lyrics.active() {
            root = root.child(self.lyrics_overlay(w, cx));
        }
        if self.motion.queue.open() || self.motion.queue.active() {
            root = root.child(self.queue_panel(w, cx));
        }
        if self.login_open {
            root = root.child(self.login_dialog(w, cx));
        }
        if let Some((m, at)) = &self.song_menu {
            root = root.child(self.song_options(m, *at, w, cx));
        }
        if let Some((p, at)) = &self.menu_list {
            root = root.child(self.list_options(p, *at, w, cx));
        }
        if let Some((m, tier)) = &self.pending_download {
            root = root.child(self.download_dialog(m, *tier, w, cx));
        }
        if let Some(m) = &self.dialogs.add {
            root = root.child(self.add_dialog(m, cx));
        }
        if self.dialogs.create {
            root = root.child(self.create_dialog(cx));
        }
        if let Some(confirm) = &self.confirm {
            root = root.child(self.confirm_dialog(confirm, cx));
        }
        if let Some((_, msg, ok)) = &self.message {
            root = root.child(
                row()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(10.))
                    .justify_center()
                    .child(
                        row()
                            .min_w(px(188.))
                            .max_w(px(552.))
                            .rounded(px(18.))
                            .py_3()
                            .px_4()
                            .gap(px(9.))
                            .shadow_md()
                            .bg(rgb(palette().background))
                            .border_1()
                            .border_color(rgb(palette().outline))
                            .child(
                                row()
                                    .size(px(22.))
                                    .justify_center()
                                    .rounded_full()
                                    .bg(rgb(if *ok {
                                        palette().success
                                    } else {
                                        palette().heart
                                    }))
                                    .child(if *ok {
                                        bi!("check-lg", 14.)
                                    } else {
                                        bi!("x-lg", 12.)
                                    }),
                            )
                            .child(
                                muted(msg.clone())
                                    .text_color(rgb(palette().text))
                                    .font_weight(FontWeight::BOLD),
                            ),
                    ),
            );
        }
        root
    }
}
