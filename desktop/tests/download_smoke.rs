//! 本地 HTTP 服务提供合成的静音 WAV，不依赖音乐平台和账号。
use chocolate_core::Music;
use chocolatemusic_lib::download::{self, Downloader, Progress};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::Mutex,
    time::Duration,
};

#[tokio::test]
async fn download_service_embeds_indexes_and_skips_existing_tracks() {
    use chocolatemusic_lib::{
        config::accounts::NavidromeAccount,
        paths::AppPaths,
        service::download::{DownloadOutcome, download_music, download_with_cancel},
        state::AppState,
    };
    let root = tempfile::tempdir().unwrap();
    let app = AppState::new(
        AppPaths {
            data_dir: root.path().join("data"),
            music_dir: root.path().join("Music"),
            documents_dir: None,
            portable: true,
        },
        None,
    );
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let mut accounts = app.config.account_data();
    accounts.data.2.push(NavidromeAccount {
        u: "offline".into(),
        url: url.clone(),
        ..Default::default()
    });
    accounts.login = [2, 0];
    app.config.save_account_data(&accounts).unwrap();
    let cover = include_bytes!("../../static/favicon.png");
    let song = Music {
        id: "sample".into(),
        name: "静音".into(),
        singer: "本地".into(),
        album: "测试专辑".into(),
        cover: format!("{url}/art.png"),
        ..Music::default()
    };
    let cancelled = download_with_cancel(|_| {}, &app, song.clone(), None, async {})
        .await
        .unwrap();
    assert!(matches!(cancelled, DownloadOutcome::Cancelled));
    assert!(app.library().unwrap().musics().unwrap().is_empty());

    std::thread::spawn(move || {
        for _ in 0..3 {
            let (mut socket, _) = server.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buf = [0; 4096];
            let n = socket.read(&mut buf).unwrap();
            let request = String::from_utf8_lossy(&buf[..n]);
            let data = if request.contains("getLyricsBySongId") {
                serde_json::to_vec(&serde_json::json!({
                    "subsonic-response": {"status":"ok", "lyricsList": {"structuredLyrics":[
                        {"line":[{"start": 100, "value":"本地字幕"}]}
                    ]}}
                }))
                .unwrap()
            } else if request.contains("art.png") {
                cover.to_vec()
            } else {
                silent_wav()
            };
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            )
            .unwrap();
            socket.write_all(&data).unwrap();
        }
    });
    let events = Mutex::new(vec![]);
    let result = download_music(|p| events.lock().unwrap().push(p), &app, song.clone(), None)
        .await
        .unwrap();
    assert!(
        matches!(
            result,
            DownloadOutcome::Downloaded {
                tagged: true,
                cover: true,
                lyrics: true,
                sidecar: true,
                ..
            }
        ),
        "{result:?}"
    );
    assert!(matches!(
        events.into_inner().unwrap().as_slice(),
        [
            Progress::Transferring { .. },
            ..,
            Progress::Metadata,
            Progress::Writing,
            Progress::Indexing
        ]
    ));
    let lib = app.library().unwrap();
    let found = lib.find(&song.name, &song.singer, 0).unwrap().unwrap();
    assert_eq!(found.music.album, song.album);
    assert_eq!(
        std::fs::read_to_string(app.paths.music_dir.join("Lyric/本地 - 静音.lrc")).unwrap(),
        "[00:00.10]本地字幕\n"
    );
    let result = download_music(|_| {}, &app, song, None).await.unwrap();
    assert!(matches!(result, DownloadOutcome::Exists { .. }));
    assert_eq!(lib.musics().unwrap().len(), 1);
}

fn silent_wav() -> Vec<u8> {
    let mut wav = b"RIFF".to_vec();
    wav.extend(8036u32.to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(8000u32.to_le_bytes());
    wav.extend(8000u32.to_le_bytes());
    wav.extend([1, 0, 8, 0]);
    wav.extend(b"data");
    wav.extend(8000u32.to_le_bytes());
    wav.resize(8044, 128);
    wav
}

fn serve(length: Option<usize>) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut socket, _) = server.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = [0u8; 4096];
        assert!(socket.read(&mut request).unwrap() > 0);
        let size = length
            .map(|n| format!("Content-Length: {n}\r\n"))
            .unwrap_or_default();
        write!(socket, "HTTP/1.1 200 OK\r\n{size}Connection: close\r\n\r\n").unwrap();
        let wav = silent_wav();
        socket.write_all(&wav[..2000]).unwrap();
        std::thread::sleep(Duration::from_millis(180));
        socket.write_all(&wav[2000..6000]).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        socket.write_all(&wav[6000..]).unwrap();
    });
    format!("http://{address}/sample.mp3")
}

#[tokio::test]
async fn transfer_and_publish_with_and_without_content_length() {
    for length in [Some(8044), None] {
        let dir = tempfile::tempdir().unwrap();
        let updates = Mutex::new(Vec::new());
        let source = Downloader::new()
            .receive(&serve(length), dir.path(), |event| {
                if let Progress::Transferring {
                    received,
                    total,
                    bytes_per_second,
                } = event
                {
                    assert_eq!(total, length.unwrap_or_default() as u64);
                    updates.lock().unwrap().push((received, bytes_per_second));
                }
            })
            .await
            .unwrap();
        let events = updates.into_inner().unwrap();
        assert_eq!(events.first().unwrap().0, 0);
        assert_eq!(events.last().unwrap().0, 8044);
        assert!(events.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        assert!(events.iter().any(|(_, speed)| *speed > 0));
        let m = Music {
            name: "测试曲目".into(),
            singer: "本地艺人".into(),
            album: "本地专辑".into(),
            ..Music::default()
        };
        let lyrics = "[00:00.10]字幕测试";
        let cover = include_bytes!("../../static/favicon.png");
        let track =
            download::save_track(source, dir.path(), &m, Some(cover), Some(lyrics)).unwrap();
        assert!(track.tagged && track.cover && track.lyrics && track.sidecar);
        assert_eq!(track.path, dir.path().join("本地艺人 - 测试曲目.wav"));
        assert_eq!(download::existing_file(dir.path(), &m).unwrap(), track.path);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("Lyric/本地艺人 - 测试曲目.lrc")).unwrap(),
            lyrics
        );
        assert_eq!(
            std::fs::read_dir(dir.path().join(".tmp")).unwrap().count(),
            0
        );
    }
}

#[tokio::test]
async fn interrupted_transfer_leaves_no_partial_file() {
    let dir = tempfile::tempdir().unwrap();
    let result = Downloader::new()
        .receive(&serve(Some(9000)), dir.path(), |_| {})
        .await;
    assert!(result.is_err());
    assert_eq!(
        std::fs::read_dir(dir.path().join(".tmp")).unwrap().count(),
        0
    );
}

#[tokio::test]
async fn local_library_prefers_edited_lyrics_and_falls_back_to_the_file() {
    use chocolatemusic_lib::{library, paths::AppPaths, service, state::AppState};
    let root = tempfile::tempdir().unwrap();
    let app = AppState::new(
        AppPaths {
            data_dir: root.path().join("data"),
            music_dir: root.path().join("Music"),
            documents_dir: None,
            portable: true,
        },
        None,
    );
    let dir = &app.paths.music_dir;
    std::fs::create_dir_all(dir).unwrap();
    let raw = tempfile::NamedTempFile::new_in(dir)
        .unwrap()
        .into_temp_path();
    std::fs::write(&raw, silent_wav()).unwrap();
    let song = Music {
        name: "测试:曲目".into(),
        singer: "A-B".into(),
        album: "测试专辑".into(),
        ..Music::default()
    };
    let lrc = "[00:00.10]内嵌文本";
    let cover = include_bytes!("../../static/favicon.png");
    let saved = download::save_track(raw, dir, &song, Some(cover), Some(lrc)).unwrap();
    let path = dir.join("Lyric/A-B - 测试_曲目.lrc");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), lrc);
    let db = app.library().unwrap();
    db.scan(dir).unwrap();
    let local = db.musics().unwrap().pop().unwrap();
    assert_eq!(local.name, song.name);
    assert_eq!(local.singer, song.singer);
    assert_eq!(local.album, song.album);
    let source: library::LocalCover =
        serde_json::from_str(local.cover.strip_prefix(library::COVER_PREFIX).unwrap()).unwrap();
    assert_eq!(source.path, saved.path);
    assert_eq!(library::embedded_cover(&source.path).unwrap(), cover);
    let lookup = || service::library::library_lyric(&app, song.name.clone(), song.singer.clone());
    let edited = "[00:00.20]修改的文本";
    std::fs::write(&path, edited).unwrap();
    assert_eq!(lookup().await.unwrap().unwrap(), edited);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(lookup().await.unwrap().unwrap(), lrc);

    // 已带标签的音频即使缺少额外资料，也应保留原图并补写独立歌词。
    let copy = tempfile::NamedTempFile::new_in(dir)
        .unwrap()
        .into_temp_path();
    std::fs::copy(&saved.path, &copy).unwrap();
    let updated = download::save_track(copy, dir, &song, None, None).unwrap();
    assert!(updated.tagged && updated.lyrics && updated.cover && updated.sidecar);
    assert_eq!(std::fs::read_to_string(path).unwrap(), lrc);
}
