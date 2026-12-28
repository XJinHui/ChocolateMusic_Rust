use chocolate_core::{Album, Music, Playlist, SearchResult, Singer};
use chocolatemusic_lib::{config::PlaybackState, service::cloud, state::AppState};
use rand::seq::SliceRandom;
use regex::Regex;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Local,
    Search(String),
    List(Collection),
    Accounts,
    Settings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Collection {
    Playlist(Playlist),
    Singer(Singer),
    Album(Album),
}

impl Collection {
    pub fn title(&self) -> &str {
        match self {
            Self::Playlist(p) => &p.name,
            Self::Singer(s) => &s.singer,
            Self::Album(a) => &a.album,
        }
    }

    pub fn cover(&self) -> &str {
        match self {
            Self::Playlist(p) => &p.cover,
            Self::Singer(s) => &s.cover,
            Self::Album(a) => &a.cover,
        }
    }

    pub fn key(&self) -> (&str, i64) {
        match self {
            Self::Playlist(p) => (&p.list_id, 0),
            Self::Album(a) => (&a.album_id, 1),
            Self::Singer(s) => (&s.singer_id, 2),
        }
    }

    pub fn from_key(id: String, kind: i64) -> Self {
        match kind {
            1 => Self::Album(Album {
                album_id: id,
                ..Default::default()
            }),
            2 => Self::Singer(Singer {
                singer_id: id,
                ..Default::default()
            }),
            _ => Self::Playlist(Playlist {
                list_id: id,
                ..Default::default()
            }),
        }
    }

    pub async fn load(&self, app: &AppState) -> chocolate_core::Result<SearchResult> {
        let mut result = SearchResult::default();
        result.music = match self {
            Self::Playlist(p) => cloud::cloud_playlist_music(app, p.list_id.clone()).await?,
            Self::Album(a) => cloud::cloud_album_music(app, a.album_id.clone()).await?,
            Self::Singer(s) => {
                let tracks = cloud::cloud_singer_music(app, s.singer_id.clone()).await?;
                result.album = cloud::cloud_singer_albums(app, s.singer_id.clone())
                    .await
                    .unwrap_or_default();
                tracks
            }
        };
        Ok(result)
    }
}

#[derive(Default)]
pub enum Load<T> {
    #[default]
    Loading,
    Ready(T),
    Failed(String),
}

/// 每次导航、重试和账号切换都使之前的请求失效。
#[derive(Default)]
pub struct Results {
    generation: u64,
    pub data: Load<SearchResult>,
}
impl Results {
    pub fn begin(&mut self) -> u64 {
        self.generation += 1;
        self.data = Load::Loading;
        self.generation
    }

    pub fn finish(&mut self, request: u64, response: Result<SearchResult, String>) -> bool {
        if request != self.generation {
            return false;
        }
        self.data = match response {
            Ok(items) => Load::Ready(items),
            Err(err) => Load::Failed(err),
        };
        true
    }
}

#[derive(Default)]
pub struct Queue {
    pub tracks: Vec<Music>,
    order: Vec<usize>,
    selected: bool,
    pub index: usize,
    pub origin: (String, i64),
}

impl Queue {
    pub fn current(&self) -> Option<&Music> {
        if self.selected {
            self.tracks.get(self.index)
        } else {
            None
        }
    }

    pub fn replace(&mut self, tracks: Vec<Music>, index: usize, origin: (String, i64), mode: u8) {
        self.selected = !tracks.is_empty();
        self.index = index.min(tracks.len().saturating_sub(1));
        self.tracks = tracks;
        self.origin = origin;
        self.reorder(mode);
    }

    pub fn prefill(&mut self, tracks: &[Music], mode: u8) {
        if self.tracks.is_empty() {
            self.tracks = tracks.to_vec();
            self.reorder(mode);
        } else {
            for m in tracks {
                if !self.tracks.iter().any(|existing| existing.id == m.id) {
                    self.order.push(self.tracks.len());
                    self.tracks.push(m.clone());
                }
            }
        }
    }
    pub fn choose(&mut self, index: usize) {
        if index < self.tracks.len() {
            self.selected = true;
            self.index = index;
        }
    }

    pub fn reorder(&mut self, mode: u8) {
        self.order = (0..self.tracks.len()).collect();
        if mode == 1 && self.tracks.len() > 1 {
            self.order.shuffle(&mut rand::thread_rng());
        }
    }

    pub fn step(&mut self, delta: isize) {
        if !self.selected {
            if let Some(&index) = self.order.first() {
                self.choose(index);
            }
            return;
        }
        if let Some(at) = self.order.iter().position(|&n| n == self.index) {
            let next = (at as isize + delta).rem_euclid(self.order.len() as isize);
            self.index = self.order[next as usize];
        }
    }

    pub fn insert_next(&mut self, track: Music) {
        if self.current().is_some_and(|m| m.id == track.id) {
            return;
        }
        if let Some(i) = self.tracks.iter().position(|m| m.id == track.id) {
            self.remove(i);
        }
        let next = if self.selected {
            (self.index + 1).min(self.tracks.len())
        } else {
            0
        };
        for index in &mut self.order {
            if *index >= next {
                *index += 1;
            }
        }
        let at = self
            .order
            .iter()
            .position(|i| *i == self.index)
            .map_or(0, |i| i + 1);
        self.tracks.insert(next, track);
        self.order.insert(at, next);
    }

    pub fn remove(&mut self, index: usize) {
        if index >= self.tracks.len() {
            return;
        }
        self.tracks.remove(index);
        self.order.retain(|&n| n != index);
        for n in &mut self.order {
            if *n > index {
                *n -= 1;
            }
        }
        if self.index > index {
            self.index -= 1;
        }
        if self.tracks.is_empty() {
            self.selected = false;
        }
        if self.index >= self.tracks.len() {
            self.index = 0;
        }
    }

    pub fn snapshot(&self, liked: bool) -> PlaybackState {
        let Some(m) = self.current() else {
            return PlaybackState::default();
        };
        PlaybackState {
            name: m.name.clone(),
            id: m.id.clone(),
            album: m.album.clone(),
            album_id: m.album_id.clone(),
            singer: m.singer.clone(),
            singer_id: m.singer_id.clone(),
            time: duration(m.time),
            cover: m.cover.clone(),
            like: liked,
            play: false,
            playlist_id: self.origin.0.clone(),
            playlist_type: self.origin.1,
        }
    }
}

pub fn saved_track(saved: PlaybackState) -> Music {
    Music {
        id: saved.id,
        name: saved.name,
        album: saved.album,
        album_id: saved.album_id,
        singer: saved.singer,
        singer_id: saved.singer_id,
        cover: saved.cover,
        time: saved
            .time
            .split(':')
            .filter_map(|s| s.parse::<i64>().ok())
            .fold(0_i64, |t, n| t.saturating_mul(60).saturating_add(n))
            .saturating_mul(1000),
    }
}

pub fn duration(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

pub fn matches(m: &Music, lower: &str) -> bool {
    lower.is_empty()
        || [&m.name, &m.singer, &m.album]
            .iter()
            .any(|s| s.to_lowercase().contains(lower))
}

pub fn is_local(m: &Music) -> bool {
    m.id == format!("{} - {}", m.singer, m.name)
}

pub fn lyrics(raw: &str) -> Vec<(i64, String)> {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[(\d{1,4}):(\d{2})(?:\.(\d{1,3}))?\]").unwrap());
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<\d+:\d{2}\.\d+>").unwrap());
    let mut lines = BTreeMap::<i64, Vec<String>>::new();
    for line in raw.lines() {
        let stripped = TAG.replace_all(line, "");
        let text = WORD.replace_all(&stripped, "");
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        for tag in TAG.captures_iter(line) {
            let min = tag[1].parse::<i64>().unwrap_or_default();
            let sec = tag[2].parse::<i64>().unwrap_or_default();
            let fraction = tag.get(3).map_or(0, |v| {
                format!("{:0<3}", v.as_str()).parse().unwrap_or_default()
            });
            lines
                .entry((min * 60 + sec) * 1000 + fraction)
                .or_default()
                .push(text.to_owned());
        }
    }
    lines
        .into_iter()
        .map(|(ms, parts)| (ms, parts.join("\n")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn earlier_results_cannot_replace_new_skeleton_or_error() {
        let mut results = Results::default();
        let a = results.begin();
        let b = results.begin();
        assert!(!results.finish(a, Ok(SearchResult::default())));
        assert!(matches!(results.data, Load::Loading));
        assert!(results.finish(b, Err("timeout".into())));
        assert!(!results.finish(a, Ok(SearchResult::default())));
        assert!(matches!(results.data, Load::Failed(_)));
        let c = results.begin();
        assert!(results.finish(c, Ok(SearchResult::default())));
        assert!(matches!(results.data, Load::Ready(_)));
    }
    #[test]
    fn shuffle_preserves_visible_order_and_current() {
        let mut q = Queue::default();
        q.replace(
            (0..5)
                .map(|n| Music {
                    id: n.to_string(),
                    ..Default::default()
                })
                .collect(),
            2,
            ("Download".into(), 0),
            1,
        );
        assert_eq!(q.current().unwrap().id, "2");
        for _ in 0..5 {
            q.step(1);
        }
        assert_eq!(q.index, 2);
        q.reorder(0);
        q.remove(0);
        assert_eq!(q.current().unwrap().id, "2");
        q.step(-2);
        assert_eq!(q.current().unwrap().id, "4");
        assert_eq!(q.snapshot(false).playlist_id, "Download");
    }
    #[test]
    fn insert_next_moves_existing_song_in_both_orders() {
        for mode in [0, 1] {
            let mut q = Queue::default();
            let tracks: Vec<_> = (0..5)
                .map(|i| Music {
                    id: i.to_string(),
                    ..Default::default()
                })
                .collect();
            let first = tracks[0].clone();
            q.replace(tracks, 3, Default::default(), mode);
            q.insert_next(first);
            assert_eq!(q.current().unwrap().id, "3");
            q.step(1);
            assert_eq!(q.current().unwrap().id, "0");
            q.step(-1);
            assert_eq!(q.current().unwrap().id, "3");
            assert_eq!(q.tracks.len(), 5);
        }
    }
    #[test]
    fn recommendation_prefill_waits_for_a_selection() {
        let mut queue = Queue::default();
        queue.prefill(
            &[Music {
                id: "a".into(),
                ..Default::default()
            }],
            0,
        );
        assert!(queue.current().is_none());
        queue.insert_next(Music {
            id: "b".into(),
            ..Default::default()
        });
        queue.step(1);
        assert_eq!(queue.current().unwrap().id, "b");
        queue.step(1);
        assert_eq!(queue.current().unwrap().id, "a");
    }
    #[test]
    fn lrc_timestamps_and_translations() {
        assert_eq!(
            lyrics("[ti:test]\n[01:02.12][00:04.002]<01:02.120>A\n[01:02.120]B"),
            vec![(4002, "A".into()), (62120, "A\nB".into())]
        );
    }
}
