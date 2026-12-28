use super::*;

const SERVICES: [SourceKind; 3] = [
    SourceKind::Kugou,
    SourceKind::Netease,
    SourceKind::Navidrome,
];

fn label(source: SourceKind) -> &'static str {
    if source == SourceKind::Netease {
        "网易云音乐"
    } else {
        source.display_name()
    }
}

fn mark(source: SourceKind, size: f32, color: Option<u32>) -> AnyElement {
    // 原图按印刷尺寸导出。保留 viewBox，避免为 20px 的服务标记解码大纹理。
    static MARKS: std::sync::LazyLock<[Arc<Image>; 3]> = std::sync::LazyLock::new(|| {
        [
            include_str!("../../../../static/images/KuGouConcept.svg"),
            include_str!("../../../../static/images/NetEaseCloud.svg"),
            include_str!("../../../../static/images/Navidrome.svg"),
        ]
        .map(|svg| {
            Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                svg.replace("1024pt", "128px").into_bytes(),
            ))
        })
    });
    let logo = &MARKS[source.as_index() as usize];
    if let Some(color) = color {
        Icon::default()
            .data(&logo.bytes)
            .size(px(size))
            .text_color(rgb(color))
            .into_any_element()
    } else {
        img(logo.clone()).size(px(size)).into_any_element()
    }
}

pub(in crate::ui) fn avatar(a: &accounts::AccountEntry, side: f32) -> AnyElement {
    if a.cover.is_empty() {
        row()
            .size(px(side))
            .rounded_full()
            .bg(rgb(palette().white))
            .justify_center()
            .child(mark(a.source, side * 0.7, None))
            .into_any_element()
    } else {
        cover(&a.cover, side, true).into_any_element()
    }
}

fn record(source: SourceKind, color: u32) -> Div {
    let mut disc = row()
        .absolute()
        .top(px(-38.))
        .right(px(-32.))
        .size(px(270.))
        .rounded_full()
        .justify_center()
        .bg(rgb(palette().white))
        .shadow_lg();
    for size in [222., 182., 142.] {
        let inset = px((270. - size) * 0.5);
        disc = disc.child(
            div()
                .absolute()
                .top(inset)
                .left(inset)
                .size(px(size))
                .rounded_full()
                .border_1()
                .border_color(rgb(palette().text).opacity(0.08)),
        );
    }
    disc.child(
        row()
            .size(px(96.))
            .rounded_full()
            .border(px(5.))
            .border_color(rgb(color).opacity(0.32))
            .shadow_md()
            .justify_center()
            .child(mark(source, 38., Some(color))),
    )
}

impl MusicView {
    fn stage(&self, w: &Window) -> Div {
        let surface = row()
            .relative()
            .min_h(px(200.))
            .p(px(30.))
            .rounded(px(32.))
            .overflow_hidden()
            .flex_shrink_0()
            .text_color(rgb(palette().white))
            .shadow_md();
        let Some(a) = self.account.current.as_ref() else {
            return surface.bg(rgb(palette().stage[3])).justify_center().child(
                column()
                    .items_center()
                    .gap_2()
                    .child(heading("暂未登录"))
                    .child("登录音乐服务后，当前账号会显示在这里。"),
            );
        };
        let color = palette().stage[a.source.as_index() as usize];
        let darker = (((color >> 16) * 82 / 100) << 16)
            | ((((color >> 8) & 255) * 82 / 100) << 8)
            | ((color & 255) * 82 / 100);
        let show = w.viewport_size().width >= px(930.);
        surface
            .bg(blend(135., color, darker))
            .when(show, |s| s.child(record(a.source, color)).pr(px(220.)))
            .child(avatar(a, 92.))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .ml_3()
                    .gap_2()
                    .child(div().text_size(px(13.)).child("当前正在聆听"))
                    .child(heading(a.nickname.clone()))
                    .child(
                        row()
                            .gap_2()
                            .child(mark(a.source, 16., Some(palette().white)))
                            .child(format!("{} · 当前使用", label(a.source))),
                    )
                    .child(
                        row()
                            .gap_2()
                            .mt_2()
                            .text_size(px(13.))
                            .child(bi!("collection-play", 14.))
                            .child(format!("{} 个已连接账号", self.account.accounts.len())),
                    ),
            )
    }

    pub(in crate::ui) fn accounts_page(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let header = row()
            .items_start()
            .gap_4()
            .child(
                column()
                    .flex_1()
                    .gap(px(6.))
                    .child(heading("账号管理").text_size(px(32.)))
                    .child(
                        muted("管理不同音乐服务中的聆听身份")
                            .text_color(rgb(palette().muted))
                            .text_size(px(14.)),
                    ),
            )
            .child(
                row()
                    .id("add-account")
                    .test_support()
                    .h(px(44.))
                    .min_w(px(116.))
                    .gap_2()
                    .justify_center()
                    .cursor_pointer()
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(palette().outline))
                    .hover(|s| s.bg(rgb(palette().floating)))
                    .child(bi!("plus", 16.))
                    .child("添加账号")
                    .on_click(tap(cx, Self::open_login)),
            );
        let mut rail = row()
            .flex_wrap()
            .flex_shrink_0()
            .gap_2()
            .mt_4()
            .p_2()
            .rounded(px(24.))
            .shadow_sm()
            .bg(rgb(palette().background));
        for source in SERVICES {
            let selected = source == self.provider;
            rail = rail.child(
                row()
                    .id(("provider", source.as_index() as usize))
                    .test_support()
                    .h(px(44.))
                    .px(px(13.))
                    .gap_2()
                    .rounded(px(18.))
                    .cursor_pointer()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .border_1()
                    .border_color(transparent_black())
                    .when(selected, |s| {
                        s.bg(rgb(palette().selection))
                            .border_color(rgb(palette().selection_line))
                            .text_color(rgb(palette().accent[0]))
                    })
                    .when(!selected, |s| s.hover(|s| s.bg(rgb(palette().floating))))
                    .when(
                        self.account
                            .current
                            .as_ref()
                            .is_some_and(|a| a.source == source),
                        |s| {
                            s.child(
                                div()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(rgb(palette().accent[0])),
                            )
                        },
                    )
                    .child(mark(source, 20., None))
                    .child(label(source))
                    .on_click(tap(cx, move |v, cx| {
                        v.provider = source;
                        cx.notify();
                    })),
            );
        }
        let mut directory = column()
            .mt_5()
            .rounded(px(28.))
            .shadow_sm()
            .bg(rgb(palette().background))
            .pb_2()
            .flex_shrink_0()
            .child(
                row()
                    .px(px(22.))
                    .pt_5()
                    .pb_4()
                    .gap(px(9.))
                    .child(mark(self.provider, 20., None))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(16.))
                            .child(label(self.provider)),
                    ),
            )
            .child(div().h_px().bg(rgb(palette().divider)));
        let mut rows = 0;
        for a in self
            .account
            .accounts
            .iter()
            .filter(|a| a.source == self.provider)
        {
            let (src, index, name, active) =
                (a.source, a.index as u32, a.nickname.clone(), a.current);
            if rows > 0 {
                directory = directory.child(
                    div()
                        .ml(px(86.))
                        .mr(px(22.))
                        .h_px()
                        .bg(rgb(palette().divider)),
                );
            }
            rows += 1;
            directory = directory.child(
                row()
                    .id(("account", index))
                    .h(px(76.))
                    .mx_2()
                    .my(px(5.))
                    .px_4()
                    .gap(px(13.))
                    .rounded(px(18.))
                    .cursor_pointer()
                    .when(active, |s| {
                        s.bg(rgb(palette().selection))
                            .border_1()
                            .border_color(rgb(palette().selection_line))
                            .text_color(rgb(palette().accent[0]))
                    })
                    .when(!active, |s| s.hover(|s| s.bg(rgb(palette().floating))))
                    .child(avatar(a, 40.))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .when(active, |s| {
                        s.child(
                            row()
                                .gap_2()
                                .child(bi!("check2", 17.))
                                .child(div().text_size(px(12.)).child("当前账号")),
                        )
                    })
                    .child(
                        controls::control("delete-account", "删除账号", bi!("trash3", 17.), 36.)
                            .text_color(rgb(palette().heart))
                            .on_click(tap(cx, move |v, cx| {
                                if !v.form.pending {
                                    v.confirm = Some(Confirm::Account(src, index, name.clone()));
                                    cx.notify();
                                }
                            })),
                    )
                    .on_click(tap(cx, move |v, cx| {
                        if !active {
                            v.switch(Some((src, index)), cx)
                        }
                    })),
            );
        }
        if rows == 0 {
            directory = directory.child(
                row()
                    .justify_center()
                    .py_7()
                    .gap(px(10.))
                    .child(bi!("person-plus", 18.))
                    .child(
                        column()
                            .gap_1()
                            .child("暂未添加账号")
                            .child(muted("登录后，账号会显示在这里。")),
                    ),
            );
        }
        let animated = directory.with_animation(
            ("directory-in", self.provider.as_index() as usize),
            Animation::new(Duration::from_millis(200)).with_easing(|t| Ease::Out.apply(t)),
            |s, t| s.opacity(t).relative().top(px(5. * (1. - t))),
        );
        column()
            .id("accounts-page")
            .track_scroll(&self.page_scroll)
            .w_full()
            .max_w(px(1291.))
            .mx_auto()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pt_5()
            .pb(px(44.))
            .text_color(rgb(palette().text))
            .child(header)
            .child(div().mt_7().flex_shrink_0().child(self.stage(w)))
            .child(
                row()
                    .mt(px(36.))
                    .gap(px(10.))
                    .child(heading("你的账号").text_size(px(18.)))
                    .child(muted(format!("{} 个已连接", self.account.accounts.len()))),
            )
            .child(rail)
            .child(animated)
            .into_any_element()
    }

    fn field(
        &self,
        idx: usize,
        label: &'static str,
        field: &Entity<InputState>,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = self.form.labels[idx].frame(w);
        let height = if idx < 4 { 56. } else { 46. };
        let focused = field.focus_handle(cx).is_focused(w);
        let state = field.clone();
        row()
            .id(("login-field", idx))
            .relative()
            .h(px(height))
            .w_full()
            .px_3()
            .flex_shrink_0()
            .rounded_full()
            .bg(rgb(palette().background))
            .border_1()
            .border_color(rgb(if focused {
                palette().accent[0]
            } else {
                palette().outline
            }))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(field)
                        .aria_label(label)
                        .appearance(false)
                        .h(px(height - 4.)),
                ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(14.))
                    .top(px(height * 0.5 * (1. - t) - 11.))
                    .px_1()
                    .text_size(px(16. - 4. * t))
                    .line_height(px(22.))
                    .text_color(rgb(if t > 0.5 {
                        palette().accent[0]
                    } else {
                        palette().secondary
                    }))
                    .bg(rgb(palette().background))
                    .cursor_text()
                    .child(label)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        state.update(cx, |input, cx| input.focus(window, cx))
                    }),
            )
    }

    pub(in crate::ui) fn login_dialog(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let f = &self.form;
        let nav = f.source == SourceKind::Navidrome;
        let mut selector = row()
            .relative()
            .w(px(280.))
            .h(px(54.))
            .justify_center()
            .bg(rgb(palette().panel))
            .rounded_full()
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .left(px(8. + 88. * self.motion.provider.frame(w)))
                    .top(px(4.))
                    .w(px(88.))
                    .h(px(46.))
                    .rounded_full()
                    .bg(selected()),
            );
        for source in SERVICES {
            selector = selector.child(
                row()
                    .id(("login-provider", source.as_index() as usize))
                    .test_support()
                    .w(px(88.))
                    .h(px(46.))
                    .justify_center()
                    .cursor_pointer()
                    .child(mark(
                        source,
                        20.,
                        (source != f.source).then_some(palette().muted),
                    ))
                    .tooltip(move |w, cx| {
                        component::tooltip::Tooltip::new(label(source)).build(w, cx)
                    })
                    .on_click(tap(cx, move |v, cx| v.pick_provider(source, cx))),
            );
        }
        let mut body = column()
            .flex_1()
            .min_h_0()
            .mt(px(10.))
            .pb_6()
            .items_center()
            .child(selector);
        let mut fields = column()
            .w(px(272.))
            .flex_1()
            .min_h_0()
            .justify_center()
            .gap(px(if nav { 8. } else { 14. }));
        if nav {
            for (idx, title, field) in [
                (4, "音乐源名称", &f.name),
                (5, "API 地址", &f.url),
                (6, "用户名", &f.user),
                (7, "密码", &f.password),
            ] {
                fields = fields.child(self.field(idx, title, field, w, cx));
            }
        } else if f.qr_mode {
            let view = if let Some(data) = &f.qr {
                img(data.clone())
                    .size(px(200.))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            } else {
                row()
                    .size(px(200.))
                    .justify_center()
                    .rounded(px(12.))
                    .bg(rgb(palette().panel))
                    .child(f.qr_status.clone())
                    .into_any_element()
            };
            fields = fields.items_center().gap(px(10.)).child(view).child(
                button("refresh-qr", "刷新二维码", true)
                    .rounded_full()
                    .h(px(45.))
                    .on_click(tap(cx, Self::qr_login)),
            );
        } else {
            let i = f.source.as_index() as usize;
            let remaining = f.countdown[i];
            fields = fields
                .child(self.field(i * 2, "手机号", &f.phone[i], w, cx))
                .child(
                    self.field(i * 2 + 1, "验证码", &f.code[i], w, cx).child(
                        row()
                            .id("sms")
                            .h(px(40.))
                            .cursor_pointer()
                            .text_size(px(14.))
                            .text_color(rgb(if remaining > 0 {
                                palette().secondary
                            } else {
                                palette().accent[0]
                            }))
                            .child(if remaining > 0 {
                                format!("{remaining} 秒后重试")
                            } else {
                                "获取验证码".to_owned()
                            })
                            .on_click(cx.listener(|v, _, w, cx| v.login(true, w, cx))),
                    ),
                );
        }
        if nav || !f.qr_mode {
            fields = fields.child(
                button("login", "登录", true)
                    .h(px(if nav { 44. } else { 48. }))
                    .mt(px(8.))
                    .rounded_full()
                    .text_size(px(18.))
                    .font_weight(FontWeight::BOLD)
                    .when(f.pending, |s| s.opacity(0.5))
                    .on_click(cx.listener(|v, _, w, cx| v.login(false, w, cx))),
            );
        }
        body = body.child(fields);
        if !nav {
            body = body.child(
                row()
                    .gap_5()
                    .flex_shrink_0()
                    .children([false, true].map(|qr| {
                        row()
                            .id(if qr { "qr-mode" } else { "phone-mode" })
                            .test_support()
                            .size(px(50.))
                            .rounded_full()
                            .cursor_pointer()
                            .justify_center()
                            .border_1()
                            .border_color(rgb(palette().border))
                            .text_color(rgb(palette().normal))
                            .when(qr == f.qr_mode, |s| {
                                s.bg(selected()).border_color(rgb(palette().accent[0]))
                            })
                            .child(if qr {
                                bi!("qr-code-scan", 20.)
                            } else {
                                bi!("phone", 20.)
                            })
                            .on_click(tap(cx, move |v, cx| {
                                if v.form.pending || v.form.qr_mode == qr {
                                    return;
                                }
                                v.form.qr_mode = qr;
                                if qr {
                                    v.qr_login(cx);
                                } else {
                                    v.form.cancel_qr();
                                    cx.notify();
                                }
                            }))
                    })),
            );
        }
        dialogs::large_dialog("登录", body, false, cx)
    }
}
