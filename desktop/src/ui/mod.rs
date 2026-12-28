macro_rules! bi {
    ($name:literal,$size:expr) => {
        gpui_kit::component::Icon::default()
            .data(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/bootstrap-icons/",
                $name,
                ".svg"
            )))
            .size(gpui_kit::px($size))
    };
}
mod dialogs;
mod downloads;
mod lyrics;
mod motion;
mod settings;
mod theme;
use motion::{Ease, Transitions, Tween};
use theme::*;
mod account;
mod browse;
mod controls;
mod model;
mod playback;
mod skeleton;
#[cfg(test)]
mod tests;
mod view;
mod widgets;

use chocolate_core::{Album, Music, Playlist, RecommendList, SearchResult, Singer};
use chocolatemusic_lib::{
    audio::player::PlayerEvent,
    cloud::SourceKind,
    config::Setting,
    service::{account as accounts, cloud, download, library, login, setting, state as saved},
    state::AppState,
};
use gpui_kit::{
    assets::IconName as Glyph,
    component::{
        Icon,
        input::{Input, InputEvent, InputState},
        slider::{SliderEvent, SliderState},
    },
    prelude::FluentBuilder,
    *,
};
use model::{Collection, Load, Page, Queue, Results, duration, is_local};
use std::{collections::HashSet, sync::Arc, time::Duration};
use tokio::{sync::mpsc::UnboundedReceiver, task::AbortHandle};
use widgets::*;

pub(crate) struct MusicView {
    app: Arc<AppState>,
    settings: Setting,
    page: Page,
    motion: Transitions,
    dialogs: dialogs::Dialogs,
    path_editor: settings::PathEditor,
    updates: settings::updates::Updates,
    provider: SourceKind,
    menu_list: Option<(Playlist, Point<Pixels>)>,
    media_scroll: [ScrollHandle; 2],
    drag_strip: Option<(usize, Pixels, Pixels)>,
    block_strip_click: bool,
    list_cache: std::collections::HashMap<(String, i64), SearchResult>,
    last_search: Option<(String, SearchResult)>,
    focus: FocusHandle,
    login_open: bool,
    song_menu: Option<(Music, Point<Pixels>)>,
    song_scroll: UniformListScrollHandle,
    page_scroll: ScrollHandle,
    pending_download: Option<(Music, u8)>,
    query: Entity<InputState>,
    filter: Entity<InputState>,
    reset_filter: bool,
    filter_indices: Option<Vec<usize>>,
    results: Results,
    request: Option<AbortHandle>,
    home: Load<RecommendList>,
    local: Load<Vec<Music>>,
    library_generation: u64,
    playlists: Vec<Playlist>,
    favorites: HashSet<String>,
    favorite_id: String,
    account: accounts::AccountOverview,
    session: u64,
    form: account::LoginForm,
    new_list: Entity<InputState>,
    confirm: Option<account::Confirm>,
    queue: Queue,
    playing: bool,
    loaded: bool,
    opening: bool,
    failed: usize,
    play_generation: u64,
    position: i64,
    length: i64,
    // 拖动时只预览时间，歌词始终读取已确认的 position。
    seek_preview: Option<i64>,
    progress: Entity<SliderState>,
    volume: Entity<SliderState>,
    lyrics: Vec<(i64, String)>,
    lyric_scroll: ScrollHandle,
    active_download: Option<downloads::Download>,
    message: Option<(u64, String, bool)>,
    notice_id: u64,
    _subscriptions: Vec<Subscription>,
}

fn input(
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<MusicView>,
) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
}

/// 网络及数据库任务交给 Tokio。只在 GPUI 线程上更新仍然存在的视图。
fn job<T: Send + 'static, E: std::fmt::Display + Send + 'static>(
    cx: &Context<MusicView>,
    work: impl Future<Output = Result<T, E>> + Send + 'static,
    finish: impl FnOnce(&mut MusicView, Result<T, String>, &mut Context<MusicView>) + 'static,
) -> AbortHandle {
    let handle = tokio::spawn(work);
    let abort = handle.abort_handle();
    cx.spawn(async move |weak, cx| {
        let result = match handle.await {
            Ok(result) => result.map_err(|e| e.to_string()),
            Err(e) if e.is_cancelled() => return,
            Err(e) => Err(e.to_string()),
        };
        let _ = weak.update(cx, |view, cx| {
            finish(view, result, cx);
            cx.notify();
        });
    })
    .detach();
    abort
}

impl MusicView {
    pub fn new(
        app: Arc<AppState>,
        mut events: UnboundedReceiver<PlayerEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = setting::setting_get(&app);
        apply_scheme(settings.color_scheme);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let query = input("搜索", window, cx);
        let filter = input("搜索", window, cx);
        let progress = cx.new(|_| SliderState::new().min(0.).max(10000.).step(1.));
        let volume =
            cx.new(|_| {
                SliderState::new().min(0.).max(100.).step(1.).default_value(
                    if settings.volume_type {
                        settings.volume as f32
                    } else {
                        0.
                    },
                )
            });
        let new_list = input("请输入歌单名", window, cx);
        let path_editor = settings::PathEditor::new(window, cx);
        let subscriptions = vec![
            cx.subscribe(&new_list, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&path_editor.input, |v, _, event, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    v.apply_typed(cx);
                }
            }),
            cx.subscribe(&query, |view, _, event, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    view.search(cx);
                }
            }),
            cx.subscribe(&filter, |view, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    view.refilter(cx);
                    cx.notify();
                }
            }),
            cx.subscribe(&progress, |view, _, event, cx| {
                if !view.loaded {
                    return;
                }
                match event {
                    SliderEvent::Change(v) => {
                        view.seek_preview =
                            Some((v.start() as f64 * view.length as f64 / 10000.) as i64);
                    }
                    SliderEvent::Release(_) => {
                        if let Some(target) = view.seek_preview.take() {
                            view.seek(target, cx);
                        }
                    }
                }
                cx.notify();
            }),
            cx.subscribe(&volume, |view, _, event, cx| {
                if let SliderEvent::Change(v) = event {
                    view.settings.volume = v.start() as f64;
                    view.settings.volume_type = true;
                    view.apply_volume();
                } else {
                    view.save_settings(cx);
                }
                cx.notify();
            }),
        ];
        // 先展示本机保存的账号与缓存，续期交给后台任务。
        let account = accounts::build_overview(&app.config.account_data());
        let home = account
            .current
            .as_ref()
            .and_then(|a| saved::recommend_cache_get(&app, a.source))
            .map_or(Load::Loading, Load::Ready);
        let mut view = Self {
            app,
            settings,
            focus,
            dialogs: Default::default(),
            motion: Default::default(),
            path_editor,
            updates: Default::default(),
            provider: account
                .current
                .as_ref()
                .map_or(SourceKind::Kugou, |a| a.source),
            menu_list: None,
            media_scroll: Default::default(),
            drag_strip: None,
            block_strip_click: false,
            list_cache: Default::default(),
            last_search: None,
            login_open: false,
            song_menu: None,
            song_scroll: Default::default(),
            page_scroll: Default::default(),
            pending_download: None,
            page: Page::Home,

            query,
            filter,
            reset_filter: false,
            filter_indices: None,
            results: Results::default(),
            request: None,
            home,
            local: Load::Loading,
            library_generation: 0,
            playlists: vec![],
            favorites: HashSet::new(),
            favorite_id: String::new(),
            account,
            session: 0,
            form: account::LoginForm::new(window, cx),
            new_list,
            confirm: None,
            queue: Queue::default(),
            playing: false,
            loaded: false,
            opening: false,
            failed: 0,
            play_generation: 0,
            position: 0,
            length: 0,
            seek_preview: None,
            progress,
            volume,
            lyrics: vec![],
            lyric_scroll: Default::default(),
            active_download: None,
            message: None,
            notice_id: 0,
            _subscriptions: subscriptions,
        };
        cx.spawn_in(window, async move |weak, cx| {
            while let Some(event) = events.recv().await {
                if weak
                    .update_in(cx, |this, win, cx| this.audio_event(event, win, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        view.apply_volume();
        view.scan(true, cx);
        view.load_accounts(true, cx);
        view.schedule_updates(cx);
        view
    }

    fn notice(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.notice_id += 1;
        let id = self.notice_id;
        let text = text.into();
        let success = matches!(
            text.as_str(),
            "歌单已更新"
                | "验证码已发送"
                | "已下载"
                | "已更改音乐与下载目录"
                | "删除成功"
                | "创建成功"
        ) || text.starts_with("下载完成")
            || text.ends_with("成功");
        self.message = Some((id, text, success));
        cx.notify();
        cx.spawn(async move |weak, cx| {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let _ = weak.update(cx, |this, cx| {
                if this.notice_id == id {
                    this.message = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == page && !matches!(page, Page::List(_) | Page::Search(_)) {
            return;
        }
        self.show(page, false, cx);
    }

    fn show(&mut self, page: Page, force: bool, cx: &mut Context<Self>) {
        self.confirm = None;
        self.motion.queue = Default::default();
        self.menu_list = None;
        self.dialogs = Default::default();
        self.motion.settings = Default::default();
        self.path_editor.editing = false;
        self.path_editor.error = None;
        self.media_scroll = Default::default();
        self.drag_strip = None;
        self.block_strip_click = false;
        self.song_scroll = Default::default();
        self.page_scroll = Default::default();
        self.song_menu = None;
        self.login_open = false;
        self.form.cancel_qr();
        self.page = page.clone();
        self.reset_filter = true;
        self.filter_indices = None;
        if let Some(request) = self.request.take() {
            request.abort();
        }
        let generation = self.results.begin();
        if self.account.current.is_some() && matches!(page, Page::Search(_) | Page::List(_)) {
            let cached = match &page {
                Page::List(list) => self
                    .list_cache
                    .get(&(list.key().0.to_owned(), list.key().1)),
                Page::Search(q) => self
                    .last_search
                    .as_ref()
                    .filter(|(s, _)| s == q)
                    .map(|(_, data)| data),
                _ => None,
            };
            if !force && let Some(data) = cached {
                self.results.finish(generation, Ok(data.clone()));
                cx.notify();
                return;
            }
            let app = self.app.clone();
            self.request = Some(job(
                cx,
                async move {
                    match page {
                        Page::Search(q) => cloud::cloud_search(&app, q).await,
                        Page::List(list) => list.load(&app).await,
                        _ => unreachable!(),
                    }
                },
                move |this, result, cx| {
                    if this.results.finish(generation, result) {
                        if let Load::Ready(data) = &this.results.data {
                            match &this.page {
                                Page::List(list) => {
                                    let key = list.key();
                                    this.list_cache
                                        .insert((key.0.to_owned(), key.1), data.clone());
                                    if key.1 == 0
                                        && let Some(p) = this
                                            .playlists
                                            .iter_mut()
                                            .find(|p| p.list_id == key.0 && p.cover.is_empty())
                                        && let Some(m) = data.music.first()
                                    {
                                        p.cover = m.cover.clone();
                                    }
                                }
                                Page::Search(q) => {
                                    this.last_search = Some((q.clone(), data.clone()))
                                }
                                _ => {}
                            }
                        }
                        this.request = None;
                        this.refilter(cx);
                    }
                },
            ));
        }

        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let q = self.query.read(cx).value().trim().to_owned();
        if !q.is_empty() {
            self.show(Page::Search(q), true, cx);
        }
    }

    fn tracks(&self) -> &[Music] {
        match &self.page {
            Page::Home if self.account.current.is_some() => {
                if let Load::Ready(data) = &self.home {
                    &data.music
                } else {
                    &[]
                }
            }
            Page::Local => {
                if let Load::Ready(data) = &self.local {
                    data
                } else {
                    &[]
                }
            }
            Page::Search(_) | Page::List(_) => {
                if let Load::Ready(data) = &self.results.data {
                    &data.music
                } else {
                    &[]
                }
            }
            _ => &[],
        }
    }

    fn refilter(&mut self, cx: &App) {
        let text = self.filter.read(cx).value().trim().to_lowercase();
        self.filter_indices = (!text.is_empty()).then(|| {
            self.tracks()
                .iter()
                .enumerate()
                .filter(|(_, m)| model::matches(m, &text))
                .map(|(i, _)| i)
                .collect()
        });
    }

    fn scan(&mut self, startup: bool, cx: &mut Context<Self>) {
        self.library_generation += 1;
        let generation = self.library_generation;
        self.local = Load::Loading;
        let app = self.app.clone();
        job(
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    let path = download::download_dir(&app);
                    chocolatemusic_lib::paths::ensure_music_dirs(&path)
                        .map_err(|e| e.to_string())?;
                    if startup {
                        let _ = chocolatemusic_lib::download::clean_temp(&path);
                    }
                    let db = app.library().map_err(|e| e.to_string())?;
                    db.scan(&path).map_err(|e| e.to_string())?;
                    db.musics().map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())?
            },
            move |this, result, cx| {
                if this.library_generation != generation {
                    return;
                }
                this.local = match result {
                    Ok(items) => {
                        if this.queue.origin.0 == "Download" && this.play_generation == 0 {
                            this.restore_queue(&items);
                        }
                        Load::Ready(items)
                    }
                    Err(err) => Load::Failed(err),
                };
                this.refilter(cx);
            },
        );
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.page {
            Page::Home if self.account.current.is_some() => self.load_home(true, cx),
            Page::Local | Page::Home => self.scan(false, cx),
            _ => self.show(self.page.clone(), true, cx),
        }
    }
}
