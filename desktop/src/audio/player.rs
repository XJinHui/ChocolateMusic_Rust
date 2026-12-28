//! 播放器封装与事件循环
//!
//! # 事件模型
//!
//! libmpv 的事件只能从创建它的线程读，所以这里起**一条专用线程**跑
//! `wait_event`。它同时承担两件事：
//!
//! 1. 处理 mpv 事件（播完、出错）；
//! 2. **轮询播放进度**（`time-pos` / `duration` / `pause`）。
//!
//! 之所以轮询而不是 `observe_property`：进度本来就是「持续变化」的量，
//! 观察属性每帧都会回调，还得自己合并节流；轮询 200ms 一次（≈5Hz）已经
//! 比界面刷新需要更密，且实现简单得多。
//!

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use super::ffi::Mpv;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug)]
pub enum PlayerEvent {
    Progress {
        position: i64,
        duration: i64,
        playing: bool,
    },
    Completed,
    Error(String),
}

/// 进度轮询间隔
///
/// 200ms ≈ 5Hz。Flutter 版依赖 media_kit 的位置流，频率相当。
const POLL_INTERVAL_SECS: f64 = 0.2;

/// 一个播放器实例
pub struct Player {
    mpv: Arc<Mpv>,
    /// 事件线程的停止标志
    running: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    /// 创建一个**不带事件循环**的播放器
    ///
    pub fn new() -> Result<Self, String> {
        Self::new_with(&[])
    }

    /// 同上，但可附加 mpv 初始化选项（初始化前生效）
    ///
    /// 测试里传 `("ao", "null")` 就能不依赖音频设备、也不出声。
    pub fn new_with(options: &[(&str, &str)]) -> Result<Self, String> {
        Ok(Self {
            mpv: Arc::new(Mpv::new_with(options)?),
            running: Arc::new(AtomicBool::new(false)),
            thread: None,
        })
    }

    /// 启动事件循环，在播放器销毁时结束。
    pub fn with_events(mut self, events: UnboundedSender<PlayerEvent>) -> Self {
        self.running.store(true, Ordering::Relaxed);
        self.thread = Some(spawn_event_loop(
            events,
            Arc::clone(&self.mpv),
            Arc::clone(&self.running),
        ));
        self
    }

    // ========================================================
    //  控制
    // ========================================================

    /// 打开并播放一个地址（本地文件路径或 http(s) URL）
    ///
    /// 打开并播放一个地址
    ///
    /// `url` 既可以是 http(s) 地址，也可以是**本地文件路径** ——
    /// 本地曲库里的歌走的就是后者（对应 Dart 的 `Uri.file(filePath)`）。
    /// mpv 认 Windows 原生路径，不用先转成 `file://`。
    ///
    /// `replace` 会顶掉当前播放的曲目 —— 与 Flutter 版的 `player.open()` 一致。
    pub fn open(&self, url: &str) -> Result<(), String> {
        self.load(url)?;
        self.set_paused(false)
    }

    /// 打开一个地址但**停在开头不播**
    ///
    /// 对应 Flutter 启动恢复时那句 `player.open(Media(url), play: false)`：
    /// 把上次那首歌装进播放器、停在 0 秒，用户点播放就能续上。
    ///
    /// ⚠️ 少了这一步，恢复出来的歌只是界面上「看起来在」，mpv 里其实没有文件，
    /// 点播放只会翻转一个空的 pause 标志，不出声。
    pub fn open_paused(&self, url: &str) -> Result<(), String> {
        self.load(url)?;
        self.set_paused(true)
    }

    /// 装载文件，**不碰 pause**
    ///
    /// ⚠️ `pause` 是 mpv 的**全局属性**，`loadfile` 不会重置它 ——
    /// 暂停状态下切歌，新的一首会一直停着，用户看到的是「点了没反应」。
    /// 所以 [`open`] / [`open_paused`] 装载完都要显式设一次。
    fn load(&self, url: &str) -> Result<(), String> {
        self.mpv.command(&["loadfile", url, "replace"])
    }

    /// 暂停 / 继续
    pub fn toggle_pause(&self) -> Result<(), String> {
        let paused = self.mpv.get_flag("pause").unwrap_or(false);
        self.set_paused(!paused)
    }

    /// 继续播放（**显式**，不做取反）
    ///
    /// 单曲循环重播用它 —— 对应 Flutter 的 `player.play()`。
    /// 用 `toggle_pause` 代替是不对的：播完那一刻 `pause` 是 `false`，
    /// 取反反而会把歌**暂停**住。
    pub fn resume(&self) -> Result<(), String> {
        self.set_paused(false)
    }

    /// 显式设置暂停状态
    pub fn set_paused(&self, paused: bool) -> Result<(), String> {
        self.mpv
            .set_property("pause", if paused { "yes" } else { "no" })
    }

    /// 跳转到指定位置（毫秒）
    pub fn seek_ms(&self, ms: i64) -> Result<(), String> {
        let secs = ms.max(0) as f64 / 1000.0;
        self.mpv
            .command(&["seek", &format!("{secs:.3}"), "absolute"])
    }

    /// 设置音量（0–100）
    pub fn set_volume(&self, volume: f64) -> Result<(), String> {
        let v = volume.clamp(0.0, 100.0);
        self.mpv.set_property("volume", &format!("{v:.1}"))
    }

    /// 停止播放并清空当前曲目
    pub fn stop(&self) -> Result<(), String> {
        self.mpv.command(&["stop"])
    }

    // ========================================================
    //  读取
    // ========================================================

    /// 当前播放位置（毫秒）；未加载曲目时为 0
    pub fn position_ms(&self) -> i64 {
        self.mpv
            .get_f64("time-pos")
            .map_or(0, |s| (s * 1000.0) as i64)
    }

    /// 总时长（毫秒）；未加载曲目时为 0
    pub fn duration_ms(&self) -> i64 {
        self.mpv
            .get_f64("duration")
            .map_or(0, |s| (s * 1000.0) as i64)
    }

    /// 当前是否正在播放（已加载曲目且未暂停）
    pub fn is_playing(&self) -> bool {
        self.mpv.get_flag("pause") == Some(false) && self.duration_ms() > 0
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // 先让事件线程退出，再销毁 mpv —— 否则线程可能访问已释放的句柄
        self.running.store(false, Ordering::Relaxed);
        self.mpv.wakeup();

        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// 起事件循环线程
fn spawn_event_loop(
    events: UnboundedSender<PlayerEvent>,
    mpv: Arc<Mpv>,
    running: Arc<AtomicBool>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut last = None;
        let mut completed = false;
        while running.load(Ordering::Relaxed) && !events.is_closed() {
            let mut ended = false;
            if let Some(ev) = mpv.wait_event(POLL_INTERVAL_SECS)
                && ev.event_id == super::ffi::MPV_EVENT_END_FILE
                && !ev.data.is_null()
            {
                // SAFETY: END_FILE 的 data 在下一次 wait_event 前有效。
                let end = unsafe { &*(ev.data as *const super::ffi::MpvEventEndFile) };
                match end.reason {
                    super::ffi::MPV_END_FILE_REASON_ERROR => {
                        let _ = events.send(PlayerEvent::Error(mpv.error_string(end.error)));
                    }
                    super::ffi::MPV_END_FILE_REASON_EOF => ended = true,
                    _ => {}
                }
            }
            let position = mpv.get_f64("time-pos").map_or(0, |s| (s * 1000.0) as i64);
            let duration = mpv.get_f64("duration").map_or(0, |s| (s * 1000.0) as i64);
            let playing = mpv.get_flag("pause") == Some(false) && duration > 0;
            if last != Some((position, duration, playing)) {
                last = Some((position, duration, playing));
                let _ = events.send(PlayerEvent::Progress {
                    position,
                    duration,
                    playing,
                });
            }
            // keep-open 模式下，mpv 可能只暂停在末尾，没有 END_FILE。
            ended |= mpv.get_flag("eof-reached") == Some(true);
            if ended && !completed {
                let _ = events.send(PlayerEvent::Completed);
            }
            completed = ended;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};

    #[test]
    #[ignore = "需要 libmpv"]
    fn reports_end_once_with_keep_open() {
        let wav = std::env::temp_dir().join("chocolate_event_test.wav");
        write_test_wav(&wav).unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let player = Player::new_with(&[("ao", "null")]).unwrap().with_events(tx);
        player.open(wav.to_str().unwrap()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut completions = 0;
        while Instant::now() < deadline {
            while let Ok(event) = rx.try_recv() {
                if matches!(event, PlayerEvent::Completed) {
                    completions += 1;
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(completions, 1);
        drop(player);
        let _ = std::fs::remove_file(&wav);
    }

    fn write_test_wav(path: &Path) -> std::io::Result<()> {
        const RATE: u32 = 44_100;
        const SECS: u32 = 2;
        let samples = RATE * SECS;

        let mut w = Vec::with_capacity(44 + (samples * 2) as usize);
        w.extend(b"RIFF");
        w.extend((36 + samples * 2).to_le_bytes());
        w.extend(b"WAVE");
        w.extend(b"fmt ");
        w.extend(16u32.to_le_bytes());
        w.extend(1u16.to_le_bytes()); // PCM
        w.extend(1u16.to_le_bytes()); // 单声道
        w.extend(RATE.to_le_bytes());
        w.extend((RATE * 2).to_le_bytes()); // 字节率
        w.extend(2u16.to_le_bytes()); // 块对齐
        w.extend(16u16.to_le_bytes()); // 位深
        w.extend(b"data");
        w.extend((samples * 2).to_le_bytes());

        for i in 0..samples {
            let t = i as f32 / RATE as f32;
            let v = (t * 440.0 * std::f32::consts::TAU).sin();
            w.extend(((v * 8000.0) as i16).to_le_bytes());
        }

        std::fs::write(path, w)
    }

    /// 真机：能真的解码并推进播放位置
    ///
    /// 用 `ao=null` 输出 —— 不依赖音频设备，测试时也不出声。
    /// 验证的是「mpv 接受文件、解析出时长、位置随时间前进」，也就是播放链路是通的。
    ///
    /// `cargo test -p chocolatemusic -- --ignored` 运行（需要 libmpv 就位）。
    #[test]
    #[ignore = "需要 libmpv；用 --ignored 运行"]
    fn plays_a_file_and_advances_position() {
        let dir = std::env::temp_dir().join("chocolate_audio_test");
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        write_test_wav(&wav).unwrap();

        let player = Player::new_with(&[("ao", "null")]).expect("应能创建播放器");

        // 未加载任何文件时读不到时长
        assert_eq!(player.duration_ms(), 0);

        player
            .open(wav.to_str().unwrap())
            .expect("打开本地文件应成功");

        // 等 mpv 解析出时长
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && player.duration_ms() == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }

        let duration = player.duration_ms();
        assert!(
            (1900..=2100).contains(&duration),
            "2 秒的音频应解析出约 2000ms，实际 {duration}ms"
        );

        // 等位置真的往前走
        let start = player.position_ms();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && player.position_ms() <= start {
            std::thread::sleep(Duration::from_millis(50));
        }

        assert!(
            player.position_ms() > start,
            "播放位置应随时间前进（起始 {start}ms，现在 {}ms）",
            player.position_ms()
        );

        // 暂停后位置应停住
        player.set_paused(true).expect("暂停应成功");
        std::thread::sleep(Duration::from_millis(300));
        let paused_at = player.position_ms();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(player.position_ms(), paused_at, "暂停后位置不应再变");

        // seek 到 1 秒
        player.seek_ms(1000).expect("seek 应成功");
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && (player.position_ms() - 1000).abs() > 200 {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            (player.position_ms() - 1000).abs() <= 200,
            "seek 到 1000ms 后位置应接近 1000ms，实际 {}ms",
            player.position_ms()
        );
    }

    /// 单曲循环：播完之后 `seek(0)` + 显式继续，应该重新放起来
    ///
    /// 对应 Flutter 的 `player.seek(Duration.zero).then((_) => player.play())`。
    ///
    /// ⚠️ 这条曾经是红的，根因有两处，缺一不可：
    /// 1. mpv 只起了 `idle=yes`、没有 `keep-open`，播到 EOF 就把文件卸了 ——
    ///    `duration` 变回 0，`seek` 直接报 "error running command"；
    /// 2. 前端调的是 `playerPlayPause()`（pause **取反**）而不是显式继续，
    ///    播完那一刻 `pause` 是 `false`，取反反而会把歌暂停住。
    ///
    /// `cargo test -p chocolatemusic replay_after_end_of_file -- --ignored --nocapture`
    #[test]
    #[ignore = "需要 libmpv；用 --ignored 运行"]
    fn replay_after_end_of_file() {
        let dir = std::env::temp_dir().join("chocolate_audio_test_replay");
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        write_test_wav(&wav).unwrap();

        let player = Player::new_with(&[("ao", "null")]).expect("应能创建播放器");
        player.open(wav.to_str().unwrap()).expect("打开应成功");

        // 等时长解析出来
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && player.duration_ms() == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(player.duration_ms() > 0, "应解析出时长");

        // 等它播完（2 秒的音频，给足余量）
        std::thread::sleep(Duration::from_millis(2600));

        assert!(
            player.duration_ms() > 0,
            "播完之后文件必须**还留着**（keep-open）—— duration 变回 0 说明被卸载了"
        );
        assert!(!player.is_playing(), "播完了就不该再报「正在播放」");

        // ↓↓↓ 完全照抄前端 `#onCompleted` 在单曲循环下做的事
        player.seek_ms(0).expect("keep-open 下 seek(0) 应成功");
        player.resume().expect("继续应成功");

        std::thread::sleep(Duration::from_millis(300));
        let after_seek = player.position_ms();
        std::thread::sleep(Duration::from_millis(500));
        let after_wait = player.position_ms();

        assert!(
            after_wait > after_seek,
            "单曲循环应从 0 秒重新播起来，但位置停在 {after_wait}ms 没动"
        );
    }

    /// 装载但**不播**：停在 0 秒，直到显式继续
    ///
    /// 对应 Flutter 启动恢复时的 `player.open(Media(url), play: false)` ——
    /// 上次那首歌要「装好但不出声」，用户点播放才响。
    ///
    /// `cargo test -p chocolatemusic open_paused_waits_for_resume -- --ignored --nocapture`
    #[test]
    #[ignore = "需要 libmpv；用 --ignored 运行"]
    fn open_paused_waits_for_resume() {
        let dir = std::env::temp_dir().join("chocolate_audio_test_open_paused");
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("tone.wav");
        write_test_wav(&wav).unwrap();

        let player = Player::new_with(&[("ao", "null")]).expect("应能创建播放器");
        player
            .open_paused(wav.to_str().unwrap())
            .expect("装载应成功");

        // 等 mpv 认出文件（时长解析出来 = 真的装上了）
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && player.duration_ms() == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(player.duration_ms() > 0, "文件应已装载（能读到时长）");

        // 等一会儿，位置不该动 —— 装载 ≠ 播放
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(
            player.position_ms(),
            0,
            "装载后不该自己播起来，用户还没点播放"
        );
        assert!(!player.is_playing(), "不该报「正在播放」");

        // 点播放 → 位置开始走
        player.resume().expect("继续应成功");
        let start = player.position_ms();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && player.position_ms() <= start {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            player.position_ms() > start,
            "点播放后位置应前进（恢复出来的歌要能接着放）"
        );
    }

    /// 本地文件路径（带空格和中文）能直接交给 mpv
    ///
    /// 本地曲库里的 `filePath` 就是这种字符串，不走 `file://` 转换。
    ///
    /// `cargo test -p chocolatemusic plays_a_local_path_with_spaces -- --ignored --nocapture`
    #[test]
    #[ignore = "需要 libmpv；用 --ignored 运行"]
    fn plays_a_local_path_with_spaces() {
        let dir = std::env::temp_dir().join("chocolate_audio_test local path");
        std::fs::create_dir_all(&dir).unwrap();
        // 歌名里带空格、连字符、中文 —— 和真实下载文件名一个形状
        let wav = dir.join("周杰伦 - 稻香.wav");
        write_test_wav(&wav).unwrap();

        let player = Player::new_with(&[("ao", "null")]).expect("应能创建播放器");
        player
            .open(wav.to_str().unwrap())
            .expect("本地路径应能打开");

        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && player.duration_ms() == 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(
            player.duration_ms() > 0,
            "带空格和中文的本地路径应能解析出时长，实际 {}ms",
            player.duration_ms()
        );
    }

    /// 真机端到端：**从云端取播放地址，再交给 mpv 播**
    ///
    /// 这条正是界面上「点一首歌」走的完整链路（`cloud_music_url` → `player_open`），
    /// 单独测它是因为前面两个测试各自只覆盖了一半 —— 本地文件能播不代表
    /// 上游给的 CDN 地址也能播（那边是 http 流、带签名、可能重定向）。
    ///
    /// 需要联网 + libmpv：`cargo test -p chocolatemusic -- --ignored`
    #[tokio::test]
    #[ignore = "需要联网 + libmpv；用 --ignored 运行"]
    async fn plays_a_real_stream_fetched_from_the_cloud() {
        use chocolate_core::CloudService;

        use crate::cloud::NeteaseService;

        let dir = std::env::temp_dir().join("chocolate_audio_stream_test");
        std::fs::create_dir_all(&dir).unwrap();

        let client = netease::NetEaseClient::with_identity_file(dir.join("netease_identity.json"));
        let svc = NeteaseService::new(client);

        // 347230 = Beyond《海阔天空》。未登录也能拿到地址。
        let url = svc
            .get_music_url("347230", 0)
            .await
            .expect("应能取到播放地址");
        assert!(!url.is_empty(), "播放地址不应为空（检查是否触发了风控）");

        let player = Player::new_with(&[("ao", "null")]).expect("应能创建播放器");
        player.open(&url).expect("打开网络流应成功");

        // 等 mpv 把流拉起来并解析出时长
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline && player.duration_ms() == 0 {
            std::thread::sleep(Duration::from_millis(100));
        }

        let duration = player.duration_ms();
        // ⚠️ 实测：**未登录时网易云只给 45 秒试听片段**（约 45000ms），不是完整歌曲。
        //    这不是 bug —— 是上游对未登录请求的限制，登录后才会给全长。
        //    所以这里只断言「流确实拉起来并能解析时长」，不假设它是几分钟。
        assert!(
            duration > 10_000,
            "应解析出可播放的时长，实际 {duration}ms —— 流可能没拉起来"
        );

        // 位置要真的往前走，才说明在解码而不是只读到了元数据
        let start = player.position_ms();
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline && player.position_ms() <= start {
            std::thread::sleep(Duration::from_millis(100));
        }

        assert!(
            player.position_ms() > start,
            "网络流的位置应随时间前进（起始 {start}ms，现在 {}ms）",
            player.position_ms()
        );

        println!("云端流播放正常：时长 {duration}ms");
    }
}
