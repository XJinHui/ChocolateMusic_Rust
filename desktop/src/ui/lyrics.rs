use super::*;

/// 在后台把封面降采样并模糊，GPUI 以原图为键缓存结果。
struct Backdrop;
impl Asset for Backdrop {
    type Source = Arc<Image>;
    type Output = Option<Arc<RenderImage>>;
    fn load(
        image: Self::Source,
        _: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        blurred_image(image)
    }
}

async fn blurred_image(image: Arc<Image>) -> Option<Arc<RenderImage>> {
    // 直接返回 GPU 使用的 BGRA 像素，避免再次编码 PNG 和等待下一轮解码。
    let mut pixels = ::image::load_from_memory(&image.bytes)
        .ok()?
        .resize_exact(144, 144, ::image::imageops::FilterType::Triangle)
        .blur(6.25)
        .into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([::image::Frame::new(pixels)])))
}

fn mix(a: u32, b: u32, f: f32) -> u32 {
    let channel =
        |n: u32| (((a >> n) & 255) as f32 * (1. - f) + ((b >> n) & 255) as f32 * f).round() as u32;
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

impl MusicView {
    pub(super) fn set_lyrics(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            self.motion.lyrics.set(1., 420, Ease::Out, cx);
            self.center_lyric();
        } else {
            self.motion.lyrics.set(0., 320, Ease::InOut, cx);
        }
        cx.notify();
    }

    pub(super) fn center_lyric(&mut self) {
        self.motion.line = Tween::fixed(1.);
        self.motion.scroll = Default::default();
        self.lyric_scroll = Default::default();
    }

    pub(super) fn change_line(&mut self, old: usize, cx: &App) {
        self.motion.previous_lyric = old;
        self.motion.line = Default::default();
        self.motion.line.set(1., 300, Ease::Out, cx);
        self.motion.scroll = Tween::fixed(f32::from(self.lyric_scroll.offset().y));
        if let Some(item) = self.lyric_scroll.bounds_for_item(self.lyric_index() + 1) {
            let bounds = self.lyric_scroll.bounds();
            let target = f32::from(bounds.top() - item.top() + bounds.size.height * 0.25);
            self.motion.scroll.set(target, 320, Ease::Out, cx);
            if cx.reduce_motion() {
                self.lyric_scroll.set_offset(point(px(0.), px(target)));
            }
        }
    }

    fn lines(&self, height: f32, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        if self.lyrics.is_empty() {
            return row()
                .flex_1()
                .justify_center()
                .child(heading("暂无歌词").text_size(px(30.)))
                .into_any_element();
        }
        let active = self.lyric_index();
        let highlight = self.motion.line.frame(w);
        let scroll = &self.lyric_scroll;
        if scroll.children_count() == 0 {
            cx.on_next_frame(w, |v, _, cx| {
                v.change_line(v.lyric_index(), cx);
                cx.notify();
            });
        }
        if self.motion.scroll.active() {
            scroll.set_offset(point(px(0.), px(self.motion.scroll.frame(w))));
        }
        let current = scroll.bounds();
        let edge = height * 0.15;
        column()
            .id("lyric-lines")
            .flex_1()
            .min_h_0()
            .track_scroll(scroll)
            .overflow_y_scroll()
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
            .child(div().h(px(height * 0.25)).flex_shrink_0())
            .children(self.lyrics.iter().enumerate().map(|(i, (ms, s))| {
                let selected = if i == active {
                    highlight
                } else if i == self.motion.previous_lyric {
                    1. - highlight
                } else {
                    0.
                };
                let opacity = scroll.bounds_for_item(i + 1).map_or(1., |b| {
                    let y = f32::from(b.center().y + scroll.offset().y - current.top());
                    (y.min(height - y) / edge).clamp(0., 1.)
                });
                let time = *ms;
                row()
                    .min_h(px(56.))
                    .flex_shrink_0()
                    .py_1()
                    .opacity(opacity)
                    .child(
                        div()
                            .id(("lyric", i))
                            .max_w_full()
                            .cursor_pointer()
                            .text_size(px(25. + selected * 5.))
                            .line_height(px(37.5 + selected * 7.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(mix(
                                palette().lyrics,
                                palette().lyric_active,
                                selected,
                            )))
                            .child(s.clone())
                            .on_click(tap(cx, move |v, cx| v.seek(time, cx))),
                    )
            }))
            .child(div().h(px(height * 0.75)).flex_shrink_0())
            .into_any_element()
    }

    pub(super) fn lyrics_overlay(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (width, height) = (
            f32::from(w.viewport_size().width),
            f32::from(w.viewport_size().height),
        );
        let side = (width * 0.4).max(200.).min(height * 0.5);
        let t = self.motion.lyrics.frame(w);
        let p = self.motion.lyrics.fraction();
        let entering = self.motion.lyrics.open();
        let bg = if entering {
            Ease::Out.apply(p / 0.75)
        } else {
            1. - Ease::Out.apply(p)
        };
        let content = if entering {
            Ease::Out.apply((p - 0.25) / 0.75)
        } else {
            bg
        };
        let (name, artist, url) = self
            .queue
            .current()
            .map_or(("", "", ""), |m| (&*m.name, &*m.singer, &*m.cover));
        let image = artwork(url, w, cx);
        let blur = w.use_asset::<Backdrop>(&image, cx).flatten();
        let background = div()
            .absolute()
            .inset_0()
            .bg(rgb(palette().overlay))
            .opacity(bg)
            .when(blur.is_none(), |layer| layer.bg(rgb(palette().stage[3])))
            .when_some(blur, |layer, b| {
                layer.child(img(b).size_full().object_fit(ObjectFit::Cover).opacity(0.5))
            });
        let y = (height - side - side / 8. - 42. - side / 20. - 70.) / 2.;
        let size = (70. + (side - 70.) * t) * (1. - 0.05 * self.motion.pressed.frame(w));
        let x = 235. + (width * 0.25 - side / 2. - 235.) * t;
        let top = height - 90. + (y - height + 90.) * t;
        let offset = (70. + (side - 70.) * t - size) * 0.5;
        let cover = row()
            .id("large-cover")
            .test_support()
            .absolute()
            .left(px(x + offset))
            .top(px(top + offset))
            .size(px(size))
            .cursor_pointer()
            .rounded(px(12. + (side / 5. - 12.) * t))
            .shadow_md()
            .child(
                img(image)
                    .size_full()
                    .rounded(px(12. + (side / 5. - 12.) * t))
                    .object_fit(ObjectFit::Cover),
            )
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
            .on_click(tap(cx, |v, cx| v.set_lyrics(false, cx)));
        let under = column()
            .absolute()
            .top(px(y + side + side / 8.))
            .left(px(width * 0.25 - (side + 50.) / 2.))
            .w(px(side + 50.))
            .child(controls::slider(&self.progress, cx, true, !self.loaded))
            .child(
                row()
                    .justify_between()
                    .text_size(px(14.))
                    .child(duration(self.shown_position()))
                    .child(duration(self.length)),
            )
            .child(div().h(px(side / 20.)))
            .child(self.transport(true, cx));
        let text = column()
            .absolute()
            .left(relative(0.55))
            .w(relative(0.4))
            .top(relative(0.10))
            .h(relative(0.80))
            .child(heading(name.to_owned()).text_size(px(30.)).h(px(45.)))
            .child(
                div()
                    .text_size(px(20.))
                    .mt(px(5.))
                    .mb(px(20.))
                    .h(px(30.))
                    .truncate()
                    .child(artist.to_owned()),
            )
            .child(self.lines(height * 0.80 - 100., w, cx));
        let bar = row()
            .absolute()
            .top_0()
            .w_full()
            .h(px(50.))
            .p(px(10.))
            .child(
                controls::control("collapse", "关闭歌词页", bi!("chevron-down", 18.), 30.)
                    .on_click(tap(cx, |v, cx| v.set_lyrics(false, cx))),
            )
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .window_control_area(WindowControlArea::Drag),
            )
            .when(cfg!(windows), |s| {
                s.child(super::view::window_buttons(w, true))
            });
        div()
            .id("lyrics-overlay")
            .test_support()
            .absolute()
            .inset_0()
            .occlude()
            .overflow_hidden()
            .child(background)
            .child(
                div()
                    .absolute()
                    .top(px(16. * (1. - content)))
                    .left_0()
                    .size_full()
                    .opacity(content)
                    .text_color(rgb(palette().white))
                    .child(under)
                    .child(text)
                    .child(bar),
            )
            .child(cover)
            .into_any_element()
    }
}
