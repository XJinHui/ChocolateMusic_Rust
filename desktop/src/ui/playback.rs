use super::*;
impl MusicView {
    pub(super) fn restore(&mut self, cx: &mut Context<Self>) {
        if self.play_generation != 0 {
            return;
        }
        let saved = saved::playback_get(&self.app);
        if saved.id.is_empty() {
            return;
        }
        let origin = (saved.playlist_id.clone(), saved.playlist_type);
        let m = model::saved_track(saved);
        if !is_local(&m) && self.account.current.is_none() {
            return;
        }
        self.length = m.time;
        self.queue
            .replace(vec![m], 0, origin.clone(), self.settings.play_type);
        if origin.0 == "Download" {
            if let Load::Ready(local) = &self.local {
                let local = local.clone();
                self.restore_queue(&local);
            }
        } else if !origin.0.is_empty() {
            let session = self.session;
            let app = self.app.clone();
            job(
                cx,
                async move { Collection::from_key(origin.0, origin.1).load(&app).await },
                move |this, result, _| {
                    if this.session == session
                        && this.play_generation == 0
                        && let Ok(items) = result
                    {
                        this.restore_queue(&items.music);
                    }
                },
            );
        }
    }

    pub(super) fn restore_queue(&mut self, items: &[Music]) {
        if let Some(current) = self.queue.current()
            && let Some(index) = items.iter().position(|m| m.id == current.id)
        {
            self.queue.replace(
                items.to_vec(),
                index,
                self.queue.origin.clone(),
                self.settings.play_type,
            );
        }
    }

    pub(super) fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.tracks().len() {
            return;
        }
        if matches!(self.page, Page::Search(_)) {
            let song = self.tracks()[index].clone();
            self.queue.insert_next(song.clone());
            if let Some(i) = self.queue.tracks.iter().position(|m| m.id == song.id) {
                self.queue.choose(i);
            }
        } else {
            let origin = match &self.page {
                Page::List(list) => list.key(),
                _ if is_local(&self.tracks()[index]) => ("Download", 0),
                _ => ("", 0),
            };
            self.queue.replace(
                self.tracks().to_vec(),
                index,
                (origin.0.to_owned(), origin.1),
                self.settings.play_type,
            );
        }
        self.failed = 0;
        self.play_current(cx);
    }

    pub(super) fn play_index(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.queue.tracks.len() {
            self.queue.choose(index);
            self.failed = 0;
            self.play_current(cx);
        }
    }

    pub(super) fn clear_queue(&mut self, cx: &mut Context<Self>) {
        self.play_generation += 1;
        self.queue = Queue::default();
        self.loaded = false;
        self.opening = false;
        self.playing = false;
        self.seek_preview = None;
        self.position = 0;
        self.length = 0;
        self.lyrics.clear();
        if let Some(p) = &self.app.audio {
            let _ = p.stop();
        }
        saved::playback_save(&self.app, Default::default());
        self.refilter(cx);
        cx.notify();
    }

    pub(super) fn remove_queue(&mut self, index: usize, cx: &mut Context<Self>) {
        let current = index == self.queue.index;
        self.queue.remove(index);
        if self.queue.tracks.is_empty() {
            self.clear_queue(cx);
        } else if current {
            self.play_current(cx);
        }
        self.refilter(cx);
        cx.notify();
    }

    pub(super) fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.opening {
            return;
        }
        if self.loaded {
            if let Some(p) = &self.app.audio
                && let Err(e) = p.toggle_pause()
            {
                self.notice(e, cx);
            }
        } else if self.queue.current().is_some() {
            self.failed = 0;
            self.play_current(cx);
        }
    }

    pub(super) fn skip(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.queue.tracks.is_empty() {
            return;
        }
        self.queue.step(delta);
        self.play_current(cx);
    }

    fn play_current(&mut self, cx: &mut Context<Self>) {
        let Some(player) = &self.app.audio else {
            self.notice("播放内核不可用，请检查 libmpv 动态库", cx);
            return;
        };
        let Some(m) = self.queue.current().cloned() else {
            return;
        };
        self.play_generation += 1;
        let generation = self.play_generation;
        if self.loaded {
            let _ = player.stop();
        }
        self.loaded = false;
        self.opening = true;
        self.seek_preview = None;
        self.playing = false;
        self.position = 0;
        self.length = m.time;
        self.lyrics.clear();
        self.lyric_scroll = Default::default();
        let app = self.app.clone();
        let tier = self.settings.quality_tier;
        let track = m.clone();
        job(
            cx,
            async move {
                let local = is_local(&track);
                let min = if local { 0 } else { tier };
                if let Ok(Some(hit)) =
                    library::library_find(&app, track.name, track.singer, min.into()).await
                    && std::path::Path::new(&hit.file_path).is_file()
                {
                    return Ok(hit.file_path);
                }
                if local {
                    return Err("找不到本地文件，请重新扫描".to_owned());
                }
                let url = cloud::cloud_music_url(&app, track.id, Some(tier.into()))
                    .await
                    .map_err(|e| e.to_string())?;
                if url.is_empty() {
                    return Err("当前音质不可用".into());
                }
                Ok(url)
            },
            move |this, result, cx| {
                if this.play_generation != generation {
                    return;
                }
                this.opening = false;
                let result = result.and_then(|path| this.app.audio.as_ref().unwrap().open(&path));
                if let Err(e) = result {
                    this.play_failed(e, cx);
                    return;
                }
                this.loaded = true;
                saved::playback_save(
                    &this.app,
                    this.queue.snapshot(this.favorites.contains(&m.id)),
                );
                let app = this.app.clone();
                job(
                    cx,
                    async move {
                        let mut text =
                            library::library_lyric(&app, m.name.clone(), m.singer.clone())
                                .await
                                .ok()
                                .flatten();
                        if text.is_none() && !is_local(&m) {
                            text = cloud::cloud_lyric(&app, m.id).await.ok();
                        }
                        Ok::<_, String>(model::lyrics(&text.unwrap_or_default()))
                    },
                    move |this, result, _| {
                        if this.play_generation == generation {
                            this.lyrics = result.unwrap_or_default();
                            this.center_lyric();
                        }
                    },
                );
            },
        );
        cx.notify();
    }

    fn play_failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.loaded = false;
        self.seek_preview = None;
        self.playing = false;
        self.failed += 1;
        self.notice(error, cx);
        if self.failed < self.queue.tracks.len() {
            self.skip(1, cx);
        } else {
            self.failed = 0;
        }
    }

    pub(super) fn shown_position(&self) -> i64 {
        self.seek_preview.unwrap_or(self.position)
    }

    pub(super) fn seek(&mut self, ms: i64, cx: &mut Context<Self>) {
        if self.loaded
            && let Some(player) = &self.app.audio
        {
            if let Err(err) = player.seek_ms(ms) {
                self.notice(err, cx);
            } else {
                let last = self.lyric_index();
                self.position = ms;
                self.change_line(last, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn lyric_index(&self) -> usize {
        self.lyrics
            .partition_point(|(ms, _)| *ms <= self.position)
            .saturating_sub(1)
    }

    pub(super) fn audio_event(
        &mut self,
        event: PlayerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.loaded {
            return;
        }
        match event {
            PlayerEvent::Progress {
                position,
                duration,
                playing,
            } => {
                self.playing = playing;
                if playing && position > 0 {
                    self.failed = 0;
                }
                if duration > 0 {
                    self.length = duration;
                }
                if self.seek_preview.is_none() {
                    let last = self.lyric_index();
                    self.position = position;
                    if self.motion.lyrics.open() && last != self.lyric_index() {
                        self.change_line(last, cx);
                    }
                    let ratio = (position as f32 / self.length.max(1) as f32).clamp(0., 1.);
                    self.progress
                        .update(cx, |state, cx| state.set_value(ratio * 10000., window, cx));
                }
            }
            PlayerEvent::Completed => {
                if self.settings.play_type == 2 {
                    self.seek(0, cx);
                    if let Some(p) = &self.app.audio
                        && let Err(e) = p.resume()
                    {
                        self.notice(e, cx);
                    }
                } else {
                    self.skip(1, cx);
                }
            }
            PlayerEvent::Error(e) => self.play_failed(e, cx),
        }
        cx.notify();
    }

    pub(super) fn apply_volume(&self) {
        if let Some(p) = &self.app.audio {
            let _ = p.set_volume(if self.settings.volume_type {
                self.settings.volume
            } else {
                0.
            });
        }
    }

    pub(super) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = setting::setting_update(&self.app, self.settings.clone()) {
            self.notice(e, cx);
        }
        cx.notify();
    }
}
