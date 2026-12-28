use super::*;
use skeleton::{Layout, loading};
use std::ops::Range;

impl MusicView {
    pub(super) fn playlist_result(
        &mut self,
        result: Result<bool, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            Ok(true) => {
                self.fetch_playlists(cx);
                self.notice("歌单已更新", cx);
                return true;
            }
            Ok(false) => self.notice("未能更新歌单", cx),
            Err(e) => self.notice(e, cx),
        }
        false
    }

    pub(super) fn edit_list(
        &mut self,
        id: String,
        music: Music,
        add: bool,
        cx: &mut Context<Self>,
    ) {
        let app = self.app.clone();
        let session = self.session;
        let list_id = id.clone();
        let track_id = music.id.clone();
        job(
            cx,
            async move {
                if add {
                    cloud::cloud_add_to_playlist(&app, list_id, track_id).await
                } else {
                    cloud::cloud_remove_from_playlist(&app, list_id, track_id).await
                }
            },
            move |this, result, cx| {
                if session != this.session || !this.playlist_result(result, cx) {
                    return;
                }
                if id == this.favorite_id {
                    if add {
                        this.favorites.insert(music.id.clone());
                    } else {
                        this.favorites.remove(&music.id);
                    }
                }
                if this.queue.origin == (id.clone(), 0) {
                    let at = this.queue.tracks.iter().position(|m| m.id == music.id);
                    if add && at.is_none() {
                        this.queue.tracks.insert(0, music.clone());
                        this.queue.index += 1;
                        this.queue.reorder(this.settings.play_type);
                    } else if !add && let Some(i) = at {
                        this.remove_queue(i, cx);
                    }
                }
                if add {
                    this.dialogs.add = None;
                }
                this.list_cache.remove(&(id.clone(), 0));
                if matches!(&this.page, Page::List(Collection::Playlist(p)) if p.list_id==id)
                    && let Load::Ready(data) = &mut this.results.data
                {
                    if add && !data.music.iter().any(|item| item.id == music.id) {
                        data.music.insert(0, music);
                    } else if !add {
                        data.music.retain(|item| item.id != music.id);
                    }
                    this.refilter(cx);
                }
            },
        );
    }

    pub(super) fn favorite(&mut self, m: Music, cx: &mut Context<Self>) {
        if self.favorite_id.is_empty() {
            self.notice("当前账号没有可用的收藏歌单", cx);
            return;
        }
        let add = !self.favorites.contains(&m.id);
        self.edit_list(self.favorite_id.clone(), m, add, cx);
    }

    fn logged_out(&self, description: &'static str, cx: &Context<Self>) -> AnyElement {
        column()
            .flex_1()
            .justify_center()
            .items_center()
            .gap(px(6.))
            .child(
                heading("未登录")
                    .text_size(px(20.))
                    .text_color(rgb(palette().normal)),
            )
            .child(muted(description))
            .child(
                button("go-login", "去登录", false)
                    .h(px(38.))
                    .mt(px(10.))
                    .px_6()
                    .rounded_full()
                    .bg(selected())
                    .text_color(rgb(palette().normal))
                    .on_click(tap(cx, Self::open_login)),
            )
            .into_any_element()
    }

    fn heart(&self, m: &Music, cx: &Context<Self>) -> Stateful<Div> {
        let liked = self.favorites.contains(&m.id);
        let song = m.clone();
        controls::control(
            "like",
            if liked { "取消收藏" } else { "收藏" },
            if liked {
                bi!("heart-fill", 20.)
            } else {
                bi!("heart", 20.)
            },
            20.,
        )
        .text_color(rgb(if liked {
            palette().heart
        } else {
            palette().icon
        }))
        .on_click(tap(cx, move |v, cx| v.favorite(song.clone(), cx)))
    }

    fn card(&self, i: usize, c: Collection, side: f32, cx: &Context<Self>) -> AnyElement {
        column()
            .id(("media", i))
            .w(px(side))
            .gap(px(5.))
            .cursor_pointer()
            .flex_shrink_0()
            .text_color(rgb(palette().normal))
            .child(
                div()
                    .rounded(px(side / 5.))
                    .shadow_md()
                    .child(cover(c.cover(), side, false)),
            )
            .child(
                div()
                    .truncate()
                    .text_center()
                    .text_size(px(18.))
                    .child(c.title().to_owned()),
            )
            .on_click(tap(cx, move |v, cx| {
                if !v.block_strip_click {
                    v.go(Page::List(c.clone()), cx)
                }
            }))
            .into_any_element()
    }

    fn strip(
        &self,
        title: &'static str,
        glyph: Glyph,
        items: impl Iterator<Item = Collection>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let n = usize::from(title == "歌手");
        column()
            .id(title)
            .flex_shrink_0()
            .gap(px(10.))
            .child(section_title(title, glyph, false))
            .child(
                row()
                    .id("strip")
                    .gap(px(10.))
                    .h(px(200.))
                    .items_start()
                    .overflow_x_scroll()
                    .track_scroll(&self.media_scroll[n])
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, e: &MouseDownEvent, _, _| {
                            v.block_strip_click = false;
                            v.drag_strip = Some((n, e.position.x, v.media_scroll[n].offset().x));
                        }),
                    )
                    .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                        if let Some((active, start, offset)) = v.drag_strip
                            && active == n
                            && e.pressed_button == Some(MouseButton::Left)
                        {
                            let dx = e.position.x - start;
                            if dx.abs() > px(4.) {
                                v.block_strip_click = true;
                            }
                            if v.block_strip_click {
                                v.media_scroll[n].set_offset(point(offset + dx, px(0.)));
                                cx.notify();
                            }
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|v, _, _, _| v.drag_strip = None),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|v, _, _, _| v.drag_strip = None),
                    )
                    .children(items.enumerate().map(|(i, c)| self.card(i, c, TILE, cx))),
            )
            .into_any_element()
    }

    fn home_page(&self, width: f32, window: &Window, cx: &Context<Self>) -> AnyElement {
        if self.account.current.is_none() {
            return self.logged_out("登录后这里会显示为你推荐的内容", cx);
        }
        let data = match &self.home {
            Load::Loading => return loading(Layout::Search).into_any_element(),
            Load::Failed(e) => return self.error(e, cx).into_any_element(),
            Load::Ready(data) => data,
        };
        let n = if width >= 1060. { 6 } else { 5 };
        let width = width.min(1275.);
        let side = ((width - 15. * (n - 1) as f32) / n as f32).min(200.);
        let mut page = column()
            .id("recommend")
            .track_scroll(&self.page_scroll)
            .w_full()
            .max_w(px(1275.))
            .mx_auto()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(40.))
            .py(px(10.));
        let first = if self
            .account
            .current
            .as_ref()
            .is_some_and(|a| a.source == SourceKind::Navidrome)
        {
            (
                "专辑",
                Glyph::Disc3,
                data.album
                    .iter()
                    .cloned()
                    .map(Collection::Album)
                    .collect::<Vec<_>>(),
            )
        } else {
            (
                "歌单",
                Glyph::ListMusic,
                data.playlist
                    .iter()
                    .cloned()
                    .map(Collection::Playlist)
                    .collect(),
            )
        };
        let singer = (
            "歌手",
            Glyph::UserRound,
            data.singer
                .iter()
                .cloned()
                .map(Collection::Singer)
                .collect(),
        );
        for (title, glyph, items) in [first, singer] {
            if items.is_empty() {
                continue;
            }
            let mut refresh = bi!("arrow-clockwise", 20.);
            if let Some((section, start)) = self.motion.refresh
                && section == title
                && !cx.reduce_motion()
            {
                window.request_animation_frame();
                refresh = refresh.rotate(radians(
                    start.elapsed().as_secs_f32() * std::f32::consts::TAU / 0.9,
                ));
            }
            page = page.child(
                column()
                    .id(title)
                    .gap(px(15.))
                    .flex_shrink_0()
                    .child(
                        section_title(title, glyph, true)
                            .child(div().flex_1())
                            .child(
                                controls::control("refresh-section", "换一批", refresh, 30.)
                                    .text_color(rgb(palette().icon))
                                    .bg(rgb(palette().panel))
                                    .rounded_full()
                                    .on_click(tap(cx, move |v, cx| v.refresh_section(title, cx))),
                            ),
                    )
                    .child(
                        row().flex_wrap().gap(px(15.)).children(
                            items
                                .into_iter()
                                .take(n * 2)
                                .enumerate()
                                .map(|(i, c)| self.card(i, c, side - 0.2, cx)),
                        ),
                    ),
            );
        }
        if !data.music.is_empty() {
            page = page.child(
                column()
                    .gap(px(15.))
                    .flex_shrink_0()
                    .child(
                        section_title("歌曲", Glyph::Music, true)
                            .child(div().flex_1())
                            .child(
                                controls::control("play-home", "播放", bi!("play", 20.), 30.)
                                    .text_color(rgb(palette().icon))
                                    .bg(rgb(palette().panel))
                                    .rounded_full()
                                    .on_click(tap(cx, |v, cx| v.select(0, cx))),
                            ),
                    )
                    .child(row().flex_wrap().gap_x(px(20.)).gap_y(px(15.)).children(
                        data.music.iter().enumerate().map(|(i, m)| {
                            let song = m.clone();
                            row()
                                .id(("recommend", i))
                                .w(px((width - 41.) / 3.))
                                .group("recommend")
                                .h(px(80.))
                                .pl(px(15.))
                                .pr(px(20.))
                                .gap(px(10.))
                                .rounded(px(16.))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(palette().panel)))
                                .child(cover(&m.cover, 60., false))
                                .child(
                                    column()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::BOLD)
                                                .text_size(px(18.))
                                                .child(m.name.clone()),
                                        )
                                        .child(muted(m.singer.clone()).text_size(px(17.))),
                                )
                                .child(
                                    self.heart(m, cx)
                                        .invisible()
                                        .group_hover("recommend", |s| s.visible()),
                                )
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                                        v.song_menu = Some((song.clone(), e.position));
                                        cx.notify();
                                    }),
                                )
                                .on_click(tap(cx, move |v, cx| v.select(i, cx)))
                        }),
                    )),
            );
        } else if data.album.is_empty() && data.singer.is_empty() && data.playlist.is_empty() {
            page = page.child(muted("没有推荐内容"));
        }
        page.into_any_element()
    }

    fn refresh_section(&mut self, title: &'static str, cx: &mut Context<Self>) {
        let Some(source) = self.account.current.as_ref().map(|a| a.source) else {
            return;
        };
        if self.motion.refresh.is_some() {
            return;
        }
        let started = std::time::Instant::now();
        self.motion.refresh = Some((title, started));
        cx.notify();
        let app = self.app.clone();
        let session = self.session;
        job(
            cx,
            async move {
                let mut data = RecommendList::default();
                match title {
                    "歌单" => {
                        data.playlist = cloud::cloud_recommend_playlists(&app, None).await?
                    }
                    "歌手" => data.singer = cloud::cloud_recommend_singers(&app, None).await?,
                    _ => data.album = cloud::cloud_recommend_albums(&app, None).await?,
                }
                Ok::<_, chocolate_core::CloudError>(data)
            },
            move |this, result, cx| {
                if session != this.session {
                    return;
                }
                let rest = 900 - (started.elapsed().as_millis() % 900) as u64;
                cx.spawn(async move |weak, cx| {
                    tokio::time::sleep(Duration::from_millis(rest)).await;
                    let _ = weak.update(cx, |v, cx| {
                        if v.motion.refresh == Some((title, started)) {
                            v.motion.refresh = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
                match result {
                    Ok(data) => {
                        if let Load::Ready(list) = &mut this.home {
                            match title {
                                "歌单" => list.playlist = data.playlist,
                                "歌手" => list.singer = data.singer,
                                _ => list.album = data.album,
                            }
                            let _ = saved::recommend_cache_save(&this.app, source, list.clone());
                        }
                    }
                    Err(e) => this.notice(e, cx),
                }
            },
        );
    }

    fn track_row(&self, index: usize, number: usize, cx: &Context<Self>) -> AnyElement {
        let track = &self.tracks()[index];
        let current = self.queue.current().is_some_and(|m| m.id == track.id);
        let local = is_local(track);
        let mut song = column().flex_1().min_w_0().gap_1().mx(px(10.)).child(
            div()
                .truncate()
                .text_size(px(18.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(if current {
                    palette().accent[0]
                } else {
                    palette().music_name
                }))
                .child(track.name.clone()),
        );
        song = song.child(
            muted(track.singer.clone())
                .text_size(px(16.))
                .when(current, |s| s.text_color(rgb(palette().accent[0]))),
        );
        let album = muted(track.album.clone())
            .w(px(200.))
            .mr(px(15.))
            .text_size(px(14.))
            .font_weight(FontWeight::BOLD);
        let actions = row()
            .w(px(70.))
            .when(!local, |s| s.child(self.heart(track, cx)));
        let m = track.clone();
        let idx = row()
            .w(px(20.))
            .mr(px(15.))
            .justify_center()
            .text_color(rgb(palette().secondary))
            .text_size(px(16.));
        let idx = if current {
            idx.child(bi!("play-fill", 25.).text_color(rgb(palette().accent[0])))
        } else {
            idx.child(number.to_string())
        };
        div()
            .h(px(ROW))
            .w_full()
            .child(
                row()
                    .id(("track", index))
                    .test_support()
                    .group("song")
                    .px(px(15.))
                    .h(px(80.))
                    .w_full()
                    .rounded(px(16.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(palette().panel)))
                    .child(idx)
                    .child(cover(&track.cover, 60., false))
                    .child(song)
                    .child(actions)
                    .child(album)
                    .child(muted(duration(track.time)).w(px(50.)).text_size(px(14.)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |v, e: &MouseDownEvent, _, cx| {
                            v.song_menu = Some((m.clone(), e.position));
                            cx.notify();
                        }),
                    )
                    .on_click(tap(cx, move |v, cx| v.select(index, cx))),
            )
            .into_any_element()
    }

    fn track_list(&self, cx: &Context<Self>) -> AnyElement {
        let len = self
            .filter_indices
            .as_ref()
            .map_or_else(|| self.tracks().len(), Vec::len);
        let body = column()
            .flex_1()
            .min_h_0()
            .relative()
            .when(!matches!(self.page, Page::Search(_)), |s| s.child(tags()));
        if len == 0 {
            return body
                .child(
                    muted(if self.filter_indices.is_some() {
                        "没有匹配的歌曲"
                    } else {
                        "这里还没有歌曲"
                    })
                    .text_center()
                    .py_5(),
                )
                .into_any_element();
        }
        body.child(
            uniform_list(
                "songs",
                len,
                cx.processor(|v, range: Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let index = v
                                .filter_indices
                                .as_ref()
                                .map_or(Some(i), |f| f.get(i).copied())?;
                            v.tracks().get(index).map(|_| v.track_row(index, i + 1, cx))
                        })
                        .collect()
                }),
            )
            .track_scroll(&self.song_scroll)
            .flex_1()
            .min_h_0()
            .w_full(),
        )
        .child(edge_fade(&self.song_scroll.0.borrow().base_handle, false))
        .into_any_element()
    }

    fn play_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        let ready = !self.tracks().is_empty();
        row()
            .id("play-list")
            .gap_2()
            .h(px(45.))
            .px_4()
            .rounded_full()
            .cursor_pointer()
            .flex_shrink_0()
            .bg(rgb(palette().disabled))
            .when(ready, |s| {
                s.bg(rgb(palette().play_all)).hover(|s| s.opacity(0.95))
            })
            .text_color(rgb(palette().white))
            .text_size(px(18.))
            .child(bi!("play-fill", 20.))
            .child("播放")
            .on_click(tap(cx, |v, cx| v.select(0, cx)))
    }

    fn list_header(&self, list: &Collection, cx: &Context<Self>) -> Div {
        let offset = -f32::from(self.song_scroll.0.borrow().base_handle.offset().y);
        let height = (170. - offset).clamp(60., 170.);
        let ratio = (height - 60.) / 110.;
        let mut info = column()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px(5.))
            .child(heading(list.title().to_owned()).text_size(px(20. + 10. * ratio)));
        if height > 120. {
            info = info
                .child(
                    row()
                        .gap_1()
                        .text_size(px(18.))
                        .text_color(rgb(palette().secondary))
                        .child(bi!("music-note", 18.))
                        .child(
                            self.filter_indices
                                .as_ref()
                                .map_or(self.tracks().len(), Vec::len)
                                .to_string(),
                        ),
                )
                .child(div().flex_1())
                .child(row().child(self.play_button(cx)));
        }
        row()
            .h(px(height))
            .flex_shrink_0()
            .gap(px(15. + 15. * ratio))
            .child(cover(
                if list.cover().is_empty() {
                    self.tracks().first().map_or("", |m| &m.cover)
                } else {
                    list.cover()
                },
                height,
                false,
            ))
            .child(info)
            .child(
                column()
                    .h_full()
                    .justify_end()
                    .pb(px(15. - 10. * ratio))
                    .child(
                        row()
                            .w(px(200.))
                            .h(px(30.))
                            .rounded_full()
                            .bg(rgb(palette().panel))
                            .px_2()
                            .gap_2()
                            .child(bi!("search", 16.))
                            .child(
                                div().min_w_0().flex_1().child(
                                    Input::new(&self.filter)
                                        .id("filter")
                                        .aria_label("歌单内搜索")
                                        .h(px(30.))
                                        .appearance(false),
                                ),
                            ),
                    ),
            )
    }

    fn error(&self, e: &str, cx: &Context<Self>) -> Div {
        empty("加载失败", e.to_owned())
            .child(button("retry", "重新加载", true).on_click(tap(cx, Self::refresh)))
    }
    pub(super) fn catalog(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let mut body = column().size_full().min_h_0();
        match &self.page {
            Page::Home => {
                return self.home_page(
                    (f32::from(window.viewport_size().width) - 270.).max(450.),
                    window,
                    cx,
                );
            }
            Page::Search(_) | Page::List(_) => {
                let search = matches!(self.page, Page::Search(_));
                if self.account.current.is_none() {
                    return self.logged_out(
                        if search {
                            "登录后就能搜索歌曲、歌手和专辑"
                        } else {
                            "登录后就能看到自己的歌单"
                        },
                        cx,
                    );
                }
                match &self.results.data {
                    Load::Loading => {
                        return loading(if search {
                            Layout::Search
                        } else {
                            Layout::Playlist
                        })
                        .into_any_element();
                    }
                    Load::Failed(e) => return self.error(e, cx).into_any_element(),
                    Load::Ready(data) => {
                        if let Page::List(list) = &self.page {
                            body = body.child(self.list_header(list, cx));
                            body = body.on_scroll(cx.listener(|_, _, _, cx| cx.notify()));
                        }
                        if search && (!data.album.is_empty() || !data.singer.is_empty()) {
                            let mut sections = column()
                                .id("search-results")
                                .track_scroll(&self.page_scroll)
                                .pt(px(10.))
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .gap(px(10.));
                            if !data.album.is_empty() {
                                sections = sections.child(self.strip(
                                    "专辑",
                                    Glyph::Disc3,
                                    data.album.iter().cloned().map(Collection::Album),
                                    cx,
                                ));
                            }
                            if !data.singer.is_empty() {
                                sections = sections.child(self.strip(
                                    "歌手",
                                    Glyph::UserRound,
                                    data.singer.iter().cloned().map(Collection::Singer),
                                    cx,
                                ));
                            }
                            if !data.music.is_empty() {
                                let visible = self
                                    .filter_indices
                                    .as_ref()
                                    .map_or(data.music.len(), Vec::len);
                                sections =
                                    sections.child(section_title("歌曲", Glyph::Music, false));
                                if visible > 100 {
                                    sections = sections.child(
                                        column()
                                            .flex_shrink_0()
                                            .h(px(400.))
                                            .child(self.track_list(cx)),
                                    );
                                } else {
                                    sections = sections.children((0..visible).map(|i| {
                                        let index =
                                            self.filter_indices.as_ref().map_or(i, |f| f[i]);
                                        div().flex_shrink_0().child(self.track_row(
                                            index,
                                            i + 1,
                                            cx,
                                        ))
                                    }));
                                }
                            }
                            return body.child(sections).into_any_element();
                        }
                        if search {
                            if data.music.is_empty() {
                                return row()
                                    .flex_1()
                                    .justify_center()
                                    .text_color(rgb(palette().secondary))
                                    .child("无搜索结果")
                                    .into_any_element();
                            }
                            body = body.child(section_title("歌曲", Glyph::Music, false));
                        }
                    }
                }
            }
            Page::Local => {
                body = body
                    .child(
                        row()
                            .gap_2()
                            .child(heading("本地下载"))
                            .child(bi!("music-note", 18.))
                            .child(self.tracks().len().to_string())
                            .child(div().flex_1())
                            .child(
                                button("scan", "重新扫描", false)
                                    .rounded_full()
                                    .on_click(tap(cx, Self::refresh)),
                            ),
                    )
                    .child(row().mt(px(10.)).child(self.play_button(cx)));
                match &self.local {
                    Load::Loading => return body.child(loading(Layout::Tracks)).into_any_element(),
                    Load::Failed(e) => return body.child(self.error(e, cx)).into_any_element(),
                    Load::Ready(items) if items.is_empty() => {
                        return body
                            .child(tags())
                            .child(
                                column()
                                    .items_center()
                                    .gap_3()
                                    .pt_5()
                                    .child(muted("下载目录里还没有歌曲")),
                            )
                            .into_any_element();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        body.child(self.track_list(cx)).into_any_element()
    }
}
