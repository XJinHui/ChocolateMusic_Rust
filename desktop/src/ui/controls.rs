use super::*;
use gpui_kit::base::slider::{Slider, SliderIndicator, SliderThumb, SliderTrack};

/// 旧版两个滑条分别为 6 / 10 像素，轨道命中区保留 24 像素。
pub(super) fn slider(
    state: &Entity<SliderState>,
    cx: &App,
    large: bool,
    disabled: bool,
) -> AnyElement {
    let size = if large { 10. } else { 6. };
    let percent = state.read(cx).percentage().end;
    let fill = if large {
        palette().white
    } else {
        palette().progress
    };
    let rail = if large {
        rgb(palette().white).opacity(0.33)
    } else {
        rgb(palette().track)
    };
    Slider::new(state)
        .horizontal()
        .disabled(disabled)
        .flex()
        .w_full()
        .items_center()
        .child(
            SliderTrack::new(state)
                .axis(Axis::Horizontal)
                .disabled(disabled)
                .flex()
                .w_full()
                .h(px(24.))
                .items_center()
                .child(
                    SliderIndicator::new(state)
                        .relative()
                        .h(px(size))
                        .w_full()
                        .bg(rail)
                        .rounded_full()
                        // 只画一次圆角，滑块只负责拖动。让填充末端的圆心对齐进度，
                        // 在起点和终点把整颗圆头限制在轨道内。
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right(relative(1. - percent))
                                .mr(px(-size / 2.))
                                .min_w(px(size))
                                .max_w_full()
                                .h_full()
                                .rounded_full()
                                .bg(rgb(fill))
                                .child(
                                    SliderThumb::new(state)
                                        .axis(Axis::Horizontal)
                                        .disabled(disabled)
                                        .absolute()
                                        .right_0()
                                        .size(px(size)),
                                ),
                        ),
                ),
        )
        .into_any_element()
}

pub(super) fn control(
    id: &'static str,
    tooltip: &'static str,
    glyph: Icon,
    side: f32,
) -> Stateful<Div> {
    row()
        .id(id)
        .justify_center()
        .cursor_pointer()
        .size(px(side))
        .flex_shrink_0()
        .hover(|s| s.opacity(0.65))
        .child(glyph)
        .tooltip(move |window, cx| component::tooltip::Tooltip::new(tooltip).build(window, cx))
}

impl MusicView {
    pub(super) fn transport(&self, large: bool, cx: &Context<Self>) -> Div {
        let (mode, skip, play) = if large {
            (30., 40., 70.)
        } else {
            (25., 35., 35.)
        };
        let (glyph, title) = match self.settings.play_type {
            1 => (bi!("shuffle", mode), "随机播放"),
            2 => (bi!("repeat-1", mode), "单曲循环"),
            _ => (bi!("repeat", mode), "列表循环"),
        };
        let playing = match (large, self.playing) {
            (true, true) => bi!("pause-fill", play),
            (true, false) => bi!("play-fill", play),
            (false, true) => bi!("pause-circle-fill", play),
            (false, false) => bi!("play-circle-fill", play),
        };
        row()
            .when(large, |s| s.w_full().justify_evenly())
            .when(!large, |s| s.gap(px(10.)))
            .text_color(rgb(if large {
                palette().white
            } else {
                palette().playback_icon
            }))
            .child(
                control("mode", title, glyph, mode).on_click(tap(cx, |v, cx| {
                    v.settings.play_type = (v.settings.play_type + 1) % 3;
                    v.queue.reorder(v.settings.play_type);
                    v.save_settings(cx);
                })),
            )
            .child(
                control("prev", "上一首", bi!("skip-start-fill", skip), skip)
                    .on_click(tap(cx, |v, cx| v.skip(-1, cx))),
            )
            .child(
                control("play", "播放 / 暂停", playing, play)
                    .test_support()
                    .on_click(tap(cx, Self::toggle)),
            )
            .child(
                control("next", "下一首", bi!("skip-end-fill", skip), skip)
                    .on_click(tap(cx, |v, cx| v.skip(1, cx))),
            )
            .child(
                control("queue", "播放列表", bi!("music-note-list", mode), mode)
                    .test_support()
                    .on_click(tap(cx, |v, cx| {
                        v.motion.queue.set(1., 220, Ease::Out, cx);
                        cx.notify();
                    })),
            )
    }

    pub(super) fn press_cover(&mut self, pressed: bool, cx: &mut Context<Self>) {
        self.motion.pressed.set(
            if pressed { 1. } else { 0. },
            if pressed { 120 } else { 200 },
            Ease::Spring,
            cx,
        );
        cx.notify();
    }

    pub(super) fn controls(&self, window: &Window, cx: &Context<Self>) -> Div {
        let current = self.queue.current();
        let (title, artist, url) =
            current.map_or(("", "", ""), |m| (&*m.name, &*m.singer, &*m.cover));
        let side = 70. * (1. - 0.05 * self.motion.pressed.frame(window));
        let front = self.motion.lyrics.open() || self.motion.lyrics.active();
        let now = row()
            .gap(px(10.))
            .w(px(160.))
            .flex_shrink_0()
            .child(
                row()
                    .id("now-playing")
                    .test_support()
                    .justify_center()
                    .size(px(70.))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .when(front, |s| s.invisible())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|v, _, _, cx| v.press_cover(true, cx)),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|v, _, _, cx| v.press_cover(false, cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|v, _, _, cx| v.press_cover(false, cx)),
                    )
                    .child(
                        div()
                            .rounded(px(12.))
                            .shadow_md()
                            .child(cover(url, side, false)),
                    )
                    .on_click(tap(cx, |v, cx| v.set_lyrics(true, cx))),
            )
            .child(
                column()
                    .w(px(80.))
                    .gap(px(5.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(18.))
                            .child(title.to_owned()),
                    )
                    .child(muted(artist.to_owned()).text_size(px(16.))),
            );
        let center = column()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(5.))
            .mx(px(20.))
            .child(self.transport(false, cx))
            .child(
                row()
                    .w_full()
                    .gap(px(10.))
                    .child(muted(duration(self.shown_position())).text_size(px(14.)))
                    .child(
                        div()
                            .flex_1()
                            .child(slider(&self.progress, cx, false, !self.loaded)),
                    )
                    .child(muted(duration(self.length)).text_size(px(14.))),
            );
        let liked = current.is_some_and(|m| self.favorites.contains(&m.id));
        let sound = self.settings.volume_type;
        let right = row()
            .mt(px(45.))
            .mr(px(10.))
            .text_color(rgb(palette().playback_icon))
            .child(
                control(
                    "heart",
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
                .on_click(tap(cx, |v, cx| {
                    if let Some(m) = v.queue.current().filter(|m| !is_local(m)) {
                        v.favorite(m.clone(), cx)
                    }
                })),
            )
            .child(
                control(
                    "mute",
                    if sound { "静音" } else { "取消静音" },
                    if sound {
                        bi!("volume-up-fill", 25.)
                    } else {
                        bi!("volume-mute-fill", 25.)
                    },
                    25.,
                )
                .ml(px(10.))
                .on_click(cx.listener(|v, _, w, cx| {
                    v.settings.volume_type = !v.settings.volume_type;
                    v.apply_volume();
                    let value = if v.settings.volume_type {
                        v.settings.volume as f32
                    } else {
                        0.
                    };
                    v.volume.update(cx, |s, cx| s.set_value(value, w, cx));
                    v.save_settings(cx);
                })),
            )
            .child(
                div()
                    .ml(px(25.))
                    .w(px(100.))
                    .child(slider(&self.volume, cx, false, false)),
            );
        row()
            .h(px(90.))
            .w_full()
            .px(px(15.))
            .rounded(px(15.))
            .flex_shrink_0()
            .bg(blend(110., palette().player[0], palette().player[1]))
            .child(now)
            .child(center)
            .child(right)
    }

    pub(super) fn close_queue(&mut self, cx: &mut Context<Self>) {
        self.motion.queue.set(0., 180, Ease::In, cx);
        cx.notify();
    }

    pub(super) fn queue_panel(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let t = self.motion.queue.frame(window);
        let mut panel = column()
            .id("queue-panel")
            .test_support()
            .absolute()
            .top(relative(0.1))
            .right(px((t - 1.) * 350.))
            .w(px(350.))
            .h(relative(0.8))
            .rounded(px(15.))
            .bg(rgb(palette().background))
            .shadow_lg()
            .px(px(10.))
            .occlude()
            .child(
                row()
                    .h(px(52.))
                    .px(px(5.))
                    .gap(px(10.))
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .child(bi!("music-note-list", 18.).text_color(rgb(palette().secondary)))
                    .child("当前播放"),
            );
        if self.queue.tracks.is_empty() {
            panel = panel.child(muted("播放列表是空的").py_5().text_center());
        } else {
            panel = panel.child(
                uniform_list(
                    "queue-list",
                    self.queue.tracks.len(),
                    cx.processor(|v, indices: std::ops::Range<usize>, _, cx| {
                        indices
                            .filter_map(|i| {
                                let m = v.queue.tracks.get(i)?;
                                let active =
                                    v.queue.current().is_some_and(|current| current.id == m.id);
                                let idx = row()
                                    .w(px(20.))
                                    .justify_center()
                                    .text_size(px(16.))
                                    .text_color(rgb(palette().secondary))
                                    .mr(px(15.));
                                let idx = if active {
                                    idx.child(
                                        bi!("play-fill", 25.).text_color(rgb(palette().accent[0])),
                                    )
                                } else {
                                    idx.child((i + 1).to_string())
                                };
                                Some(
                                    div().h(px(90.)).child(
                                        row()
                                            .id(("queue-item", i))
                                            .h(px(80.))
                                            .px(px(15.))
                                            .rounded(px(16.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(rgb(palette().panel)))
                                            .child(idx)
                                            .child(cover(&m.cover, 60., false))
                                            .child(
                                                column()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .ml(px(10.))
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_size(px(18.))
                                                            .text_color(rgb(if active {
                                                                palette().accent[0]
                                                            } else {
                                                                palette().music_name
                                                            }))
                                                            .child(m.name.clone()),
                                                    )
                                                    .child(
                                                        muted(m.singer.clone())
                                                            .text_size(px(16.))
                                                            .when(active, |s| {
                                                                s.text_color(rgb(
                                                                    palette().accent[0]
                                                                ))
                                                            }),
                                                    ),
                                            )
                                            .on_click(tap(cx, move |v, cx| v.play_index(i, cx))),
                                    ),
                                )
                            })
                            .collect()
                    }),
                )
                .flex_1()
                .min_h_0(),
            );
        }
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("dismiss-queue")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgb(palette().overlay).opacity(t * 0.30))
                    .on_click(tap(cx, Self::close_queue)),
            )
            .child(panel)
            .into_any_element()
    }
}
