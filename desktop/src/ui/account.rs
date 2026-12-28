mod views;
use super::*;
pub(super) use views::avatar;

#[derive(Clone)]
pub(super) enum Confirm {
    Account(SourceKind, u32, String),
    Playlist(String, String),
}

pub(super) struct LoginForm {
    source: SourceKind,
    phone: [Entity<InputState>; 2],
    code: [Entity<InputState>; 2],
    countdown: [u32; 2],
    qr_mode: bool,
    labels: [Tween; 8],
    _watch: Vec<Subscription>,
    url: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    name: Entity<InputState>,
    pending: bool,
    qr: Option<Arc<Image>>,
    qr_status: String,
    poll: Option<AbortHandle>,
    revision: u64,
}

impl LoginForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<MusicView>) -> Self {
        let phone = [input("", window, cx), input("", window, cx)];
        let code = [input("", window, cx), input("", window, cx)];
        let name = input("", window, cx);
        let url = input("", window, cx);
        let user = input("", window, cx);
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let mut watch = vec![];
        for (index, field) in [
            &phone[0], &code[0], &phone[1], &code[1], &name, &url, &user, &password,
        ]
        .into_iter()
        .enumerate()
        {
            watch.push(
                cx.subscribe_in(field, window, move |v, state, _: &InputEvent, w, cx| {
                    let raised =
                        !state.read(cx).value().is_empty() || state.focus_handle(cx).is_focused(w);
                    v.form.labels[index].set(if raised { 1. } else { 0. }, 150, Ease::Out, cx);
                    cx.notify();
                }),
            );
        }
        Self {
            source: SourceKind::Kugou,
            phone,
            code,
            url,
            user,
            name,
            password,
            countdown: [0; 2],
            qr_mode: false,
            labels: Default::default(),
            _watch: watch,
            pending: false,
            qr: None,
            qr_status: String::new(),
            poll: None,
            revision: 0,
        }
    }

    pub(super) fn cancel_qr(&mut self) {
        self.revision += 1;
        if let Some(handle) = self.poll.take() {
            handle.abort();
        }
        self.qr = None;
        self.qr_status.clear();
    }
}

impl MusicView {
    pub(super) fn load_accounts(&mut self, startup: bool, cx: &mut Context<Self>) {
        self.session += 1;
        let session = self.session;
        let app = self.app.clone();
        job(
            cx,
            async move {
                let mut info = accounts::account_list(&app).await?;
                let mut warning = None;
                if startup && info.current.is_some() {
                    match accounts::account_login(&app).await {
                        Ok(true) => info = accounts::account_list(&app).await?,
                        Ok(false) => {
                            info = accounts::account_logout(&app).await?;
                            warning = Some("登录已过期，请重新登录".to_owned());
                        }
                        Err(e) => warning = Some(e.to_string()),
                    }
                }
                Ok::<_, chocolate_core::CloudError>((info, warning))
            },
            move |this, result, cx| {
                if session != this.session {
                    return;
                }
                let (info, warning) = match result {
                    Ok(v) => v,
                    Err(e) => {
                        this.notice(e, cx);
                        return;
                    }
                };
                this.account = info;
                if let Some(a) = &this.account.current
                    && !this.login_open
                {
                    this.provider = a.source;
                }
                if let Some(w) = warning {
                    this.notice(w, cx);
                }
                if startup {
                    this.restore(cx);
                }
                if this.account.current.is_some() {
                    this.fetch_playlists(cx);
                    this.load_home(false, cx);
                }
            },
        );
    }

    fn changed_account(&mut self, cx: &mut Context<Self>) {
        self.form.cancel_qr();
        self.account.current = None;
        self.playlists.clear();
        self.favorites.clear();
        self.favorite_id.clear();
        self.home = Load::Loading;
        self.list_cache.clear();
        self.last_search = None;
        self.motion.refresh = None;
        self.clear_queue(cx);
        let page = match &self.page {
            Page::Accounts => Page::Accounts,
            Page::Local => Page::Local,
            _ => Page::Home,
        };
        self.show(page, false, cx);
        self.dialogs.clear_query = true;
        self.load_accounts(false, cx);
    }

    pub(super) fn fetch_playlists(&mut self, cx: &mut Context<Self>) {
        let app = self.app.clone();
        let session = self.session;
        job(
            cx,
            async move {
                let lists = cloud::cloud_playlists(&app).await?;
                let id = cloud::cloud_favorite_playlist_id(&app)
                    .await
                    .unwrap_or_default();
                let ids = cloud::cloud_favorite_ids(&app).await.unwrap_or_default();
                Ok::<_, chocolate_core::CloudError>((lists, id, ids))
            },
            move |this, result, cx| {
                if session != this.session {
                    return;
                }
                match result {
                    Ok((lists, id, ids)) => {
                        this.playlists = lists;
                        this.favorite_id = id;
                        this.favorites = ids.into_iter().collect();
                    }
                    Err(e) => this.notice(e, cx),
                }
            },
        );
    }

    pub(super) fn load_home(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let Some(source) = self.account.current.as_ref().map(|a| a.source) else {
            return;
        };
        let app = self.app.clone();
        let session = self.session;
        self.home = if refresh {
            Load::Loading
        } else {
            saved::recommend_cache_get(&app, source).map_or(Load::Loading, Load::Ready)
        };
        job(
            cx,
            async move { cloud::cloud_recommend(&app, None).await },
            move |this, result, cx| {
                if session != this.session {
                    return;
                }
                match result {
                    Ok(list) => {
                        let _ = saved::recommend_cache_save(&this.app, source, list.clone());
                        if this.queue.origin.0.is_empty() {
                            this.queue.prefill(&list.music, this.settings.play_type);
                        }
                        this.home = Load::Ready(list);
                    }
                    Err(e) if matches!(this.home, Load::Ready(_)) => this.notice(e, cx),
                    Err(e) => this.home = Load::Failed(e),
                }
            },
        );
        cx.notify();
    }

    pub(super) fn pick_provider(&mut self, source: SourceKind, cx: &mut Context<Self>) {
        if self.form.pending {
            return;
        }
        self.form.cancel_qr();
        self.form.source = source;
        self.motion
            .provider
            .set(source.as_index() as f32, 220, Ease::Out, cx);
        if self.form.qr_mode && source != SourceKind::Navidrome {
            self.qr_login(cx);
        }

        cx.notify();
    }

    fn qr_login(&mut self, cx: &mut Context<Self>) {
        if self.form.pending {
            return;
        }
        self.form.cancel_qr();
        let source = self.form.source;
        let revision = self.form.revision;
        self.form.qr_status = "正在获取二维码".into();
        let app = self.app.clone();
        self.form.poll = Some(job(
            cx,
            async move { login::login_qr_create(&app, source).await },
            move |this, result, cx| {
                if this.form.revision != revision {
                    return;
                }
                match result {
                    Ok(code) => {
                        this.form.qr = data_image(&code.image);
                        if this.form.qr.is_none() {
                            this.form.qr_status = "二维码加载失败，请重试".into();
                            return;
                        }
                        this.form.qr_status = format!("使用{}扫码", source.display_name());
                        this.poll_qr(code.key, cx);
                    }
                    Err(e) => this.form.qr_status = e,
                }
            },
        ));
        cx.notify();
    }

    fn poll_qr(&mut self, key: String, cx: &mut Context<Self>) {
        let app = self.app.clone();
        let source = self.form.source;
        let revision = self.form.revision;
        self.form.poll = Some(job(
            cx,
            async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                login::login_qr_poll(&app, source, key.clone())
                    .await
                    .map(|state| (state, key))
            },
            move |this, result, cx| {
                if this.form.revision != revision {
                    return;
                }
                match result {
                    Ok((login::QrState::Confirmed { .. }, _)) => this.changed_account(cx),
                    Ok((login::QrState::Expired, _)) => this.qr_login(cx),
                    Ok((state, key)) => {
                        if matches!(state, login::QrState::Scanned) {
                            this.form.qr_status = "请在手机上确认".into();
                        }
                        this.poll_qr(key, cx);
                    }
                    Err(e) => this.form.qr_status = e,
                }
            },
        ));
    }

    fn login(&mut self, sms: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.pending {
            return;
        }
        let source = self.form.source;
        let text = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let idx = (source.as_index() as usize).min(1);
        if sms && self.form.countdown[idx] > 0 {
            return;
        }
        let phone = text(&self.form.phone[idx]);
        let code = text(&self.form.code[idx]);
        let url = text(&self.form.url);
        let user = text(&self.form.user);
        let pass = self.form.password.read(cx).value().to_string();
        let name = text(&self.form.name);
        if source == SourceKind::Navidrome {
            if name.is_empty() || url.is_empty() || user.is_empty() || pass.is_empty() {
                self.notice("请填写音乐源名称、API 地址、用户名和密码", cx);
                return;
            }
            self.form
                .password
                .update(cx, |field, cx| field.set_value("", window, cx));
        } else if phone.is_empty() || (!sms && code.is_empty()) {
            self.notice("请填写手机号和验证码", cx);
            return;
        }
        self.form.cancel_qr();
        self.form.pending = true;
        let app = self.app.clone();
        job(
            cx,
            async move {
                if source == SourceKind::Navidrome {
                    login::login_by_navidrome(&app, url, user, pass, name).await
                } else if sms {
                    login::login_send_code(&app, source, phone).await
                } else {
                    login::login_by_mobile(&app, source, phone, code).await
                }
            },
            move |this, result, cx| {
                this.form.pending = false;
                match result {
                    Ok(true) if sms => {
                        this.countdown(idx, cx);
                        this.notice("验证码已发送", cx);
                    }
                    Ok(true) => {
                        this.changed_account(cx);
                        this.notice("登录成功", cx);
                    }
                    Ok(false) => this.notice("操作失败，请检查登录信息", cx),
                    Err(e) => this.notice(e, cx),
                }
            },
        );
        cx.notify();
    }

    fn switch(&mut self, account: Option<(SourceKind, u32)>, cx: &mut Context<Self>) {
        if self.form.pending {
            return;
        }
        self.form.pending = true;
        self.clear_queue(cx);
        self.form.cancel_qr();
        let app = self.app.clone();
        job(
            cx,
            async move {
                if let Some((source, index)) = account {
                    let ok = accounts::account_switch(&app, source, index).await?;
                    if !ok {
                        accounts::account_logout(&app).await?;
                    }
                    Ok(ok)
                } else {
                    accounts::account_logout(&app).await.map(|_| true)
                }
            },
            |this, result, cx| {
                this.form.pending = false;
                match result {
                    Ok(ok) => {
                        this.changed_account(cx);
                        if !ok {
                            this.notice("账号验证失败，请重新登录", cx);
                        }
                    }
                    Err(e) => this.notice(e, cx),
                }
            },
        );
        cx.notify();
    }

    pub(super) fn confirm_action(&mut self, cx: &mut Context<Self>) {
        let Some(action) = self.confirm.take() else {
            return;
        };
        let app = self.app.clone();
        match action {
            Confirm::Account(source, index, _) => {
                let current = self
                    .account
                    .current
                    .as_ref()
                    .is_some_and(|a| a.source == source && a.index == index as usize);
                self.form.cancel_qr();
                self.form.pending = true;
                job(
                    cx,
                    async move { accounts::account_delete(&app, source, index).await },
                    move |this, result, cx| {
                        this.form.pending = false;
                        match result {
                            Ok(_) if current => this.changed_account(cx),
                            Ok(info) => this.account = info,
                            Err(e) => this.notice(e, cx),
                        }
                    },
                );
            }
            Confirm::Playlist(id, _) => {
                job(
                    cx,
                    async move { cloud::cloud_delete_playlist(&app, id).await },
                    |this, result, cx| {
                        if this.playlist_result(result, cx) {
                            this.list_cache.clear();
                            if matches!(this.page, Page::List(_)) {
                                this.go(Page::Home, cx);
                            }
                        }
                    },
                );
            }
        }
        cx.notify();
    }

    pub(super) fn open_login(&mut self, cx: &mut Context<Self>) {
        self.login_open = true;
        self.dialogs.reset_login = true;
        self.form.source = SourceKind::Kugou;
        self.motion.provider = Default::default();
        self.form.qr_mode = false;
        cx.notify();
    }

    pub(super) fn close_login(&mut self, cx: &mut Context<Self>) {
        self.login_open = false;
        self.form.cancel_qr();
        cx.notify();
    }

    fn countdown(&mut self, index: usize, cx: &mut Context<Self>) {
        self.form.countdown[index] = 60;
        cx.spawn(async move |weak, cx| {
            for remaining in (0..60).rev() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if weak
                    .update(cx, |v, cx| {
                        v.form.countdown[index] = remaining;
                        if v.login_open {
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
    }
}
