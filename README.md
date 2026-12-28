<p align="center"><img src="static/images/app_icon.png" width="92" alt="巧克力音乐"></p>
<h1 align="center">巧克力音乐 · Chocolate Music</h1>
<p align="center">Rust · GPUI Kit · Windows x64</p>
<p align="center"><a href="https://github.com/XJinHui/ChocolateMusic_Rust/releases/latest">下载最新版</a> · <a href="https://github.com/XJinHui/ChocolateMusic_Rust/releases">版本记录</a> · <a href="https://github.com/XJinHui/ChocolateMusic_Rust/issues">反馈问题</a></p>

巧克力音乐是一款使用 Rust 和 GPUI Kit 开发的桌面音乐播放器。支持酷狗音乐、网易云、Navidrome / Subsonic 和本地音乐。Windows 是主要运行平台。

![原版灰白蓝和蓝紫版歌单界面，使用模拟数据](docs/images/theme-comparison.png)

## 安装与升级

在 [GitHub Releases](https://github.com/XJinHui/ChocolateMusic_Rust/releases/latest) 下载适合自己的 Windows x64 版本。所有版本均可在 **设置 → 界面配色** 中随时切换原版灰白蓝与蓝紫。

- **安装版**　下载以 `-setup.exe` 结尾的文件，运行安装向导。默认安装到 `%LOCALAPPDATA%\Programs\ChocolateMusic`，仅为当前用户安装，可选择创建桌面快捷方式。通过 Windows 的「已安装的应用」卸载时，会保留歌曲和个人设置。
- **便携版**　完整解压 ZIP 到自己可写的目录，保持 `chocolatemusic.exe` 和 `libmpv-2.dll` 在一起，双击程序启动。两个 ZIP 仅首次使用时的默认配色不同。
- **已有用户**　同版本重新打包不会触发自动更新。请先退出播放器并备份 `data/` 和 `Music/`，再将新 ZIP 解压至原目录，或将安装目录选为原播放器目录。换目录时可将旧版的这两个目录复制到新目录。

## 界面配色

点击右上角齿轮，在设置页顶部选择配色。更改立即应用到整个窗口，保存在 `data/setting.json` 的 `colorScheme` 字段中。重启和更新后仍保留选择。

![同一窗口内切换两套配色](docs/images/appearance.png)

## 自动更新与镜像

在 **设置 → 软件更新** 中查看版本，选择更新方式和下载来源。

![软件更新设置](docs/images/update-settings.png)

| 方式 | 行为 |
| --- | --- |
| 自动更新，默认 | 安装版和便携版启动约 6 秒后检查，持续运行时每 24 小时检查一次。发现匹配的稳定版后下载，正常退出时安装，也可以选择立即重启。 |
| 仅提醒 | 自动检查，发现新版本时提醒。点击「下载更新」后才会下载。 |
| 手动检查 | 只在点击「检查更新」时连接版本服务。 |

默认直连 GitHub。可选第三方镜像 `ghfast.top` 和 `gh-proxy.com` 仅代理公开更新包，下载失败或校验不符时自动重试官方直连。选择镜像后，该服务会收到你的 IP 和公开下载链接。版本号和 SHA-256 摘要始终来自 GitHub 官方 API，因此检查版本需要能访问 `api.github.com`。软件更新不向镜像发送音乐账号、歌曲或本地配置。

自动更新按架构和配色选择 ZIP，忽略草稿、预发布和旧版本。安装前会再次校验摘要。Windows PowerShell 仅替换程序、播放内核和图标授权文件，失败时尝试恢复备份。若更新失败，请关闭其他播放器实例，检查目录写权限，并查看程序旁的 `ChocolateMusic-update-error.log`。也可以从发布页手动升级。调试构建只支持手动查询并打开发布页。

## 从源码运行

使用 Rust stable 和 Windows MSVC 工具链。Windows 需要 Visual Studio 的 C++ 桌面开发工具和 Windows SDK。项目使用 Rust 2024 edition，已在 Rust 1.100.1 上验证。

在仓库根目录运行

```powershell
cargo run --locked
```

桌面应用是工作区的默认成员。运行时无需 Node.js、pnpm、Vite 或 WebView。播放需要 libmpv。在 Windows 上将 `libmpv-2.dll` 放在 `desktop/libmpv/`，构建脚本会把它复制到可执行文件旁边。动态库不进入版本库，缺少时仍可以启动界面。

## 配色开发与构建

两套配色共用同一套页面、交互、动画和填充图标。

| 配色 | 运行 | 生成 Windows 便携包 |
| --- | --- | --- |
| 原版灰白蓝，默认 | `cargo run --locked` | `./tool/build_portable.ps1` |
| 当前蓝紫版 | `cargo run --locked --features modern` | `./tool/build_portable.ps1 -Modern` |

构建选项只决定没有保存配色时的默认值。两套颜色集中在 [desktop/src/ui/theme.rs](desktop/src/ui/theme.rs) 的 `ORIGINAL` 和 `MODERN`。颜色写作 `0xRRGGBB`，渐变填写两个颜色值，两者相同时显示纯色。蓝紫版通过 `..ORIGINAL` 继承未单独设置的颜色。

## 操作

- 点击左上角账号区域。没有保存的账号时直接打开登录框，否则进入账号管理。酷狗和网易云支持扫码或手机验证码，Navidrome 使用音乐源名称、服务器地址、用户名及密码。
- 在顶部搜索栏按回车。未登录时，推荐、我喜欢和搜索页显示登录提示。本地下载无需登录。在线搜索和歌单加载时显示骨架屏，快速切换会取消旧请求，失败后可以重试。
- 在右上角设置中更改下载地址，到「本地下载」中重新扫描。扫描只检查目录第一层。建议音频命名为 `歌手 - 歌名.flac`，歌词放在 `Lyric/歌手 - 歌名.lrc`。
- 点击歌曲播放，点击播放栏封面查看歌词，点击歌词跳转。播放栏支持列表循环、随机播放、单曲循环、拖动进度和静音。列表图标打开当前队列。
- 右键歌曲可选择下一首播放、添加到歌单、下载或从歌单移除。可用操作由歌曲来源和歌单归属决定。右键侧栏歌单可发起删除，并在确认后执行。

## 下载与离线播放

在歌曲右键菜单中选择「下载」，选好音质后开始。进度条会显示已传输的大小、总大小和速度。音乐源没有提供文件长度时，进度条循环移动，只显示已下载大小和速度。获取地址、传输音频和获取封面歌词时可以取消。开始写入文件后请等待保存完成。

![下载状态示例](docs/images/download-progress.png)

下载时会按文件内容识别格式，写入歌名、歌手、专辑、封面和带时间戳的歌词，保留原始音频编码。歌词还会单独保存为 `Lyric/歌手 - 歌名.lrc`。没有歌词时不会生成空文件。标签不兼容时会保留原音频，并在下载完成时提示。已存在且音质满足要求的文件会跳过下载。

「本地下载」优先显示音频中的内嵌封面。没有内嵌图片时会尝试曲库保存的封面地址，最后使用默认图。播放时优先使用可编辑的独立歌词，找不到时读取内嵌歌词。旧曲库也支持这一逻辑，无需批量改写文件。

## 构建与分发

```powershell
cargo build --release --locked
```

Windows 便携版需要把 `target/release/chocolatemusic.exe` 和 `target/release/libmpv-2.dll` 放在同一文件夹。应用图标来自 `desktop/icons/icon.ico`，由 `desktop/app.rc` 编入 Windows 程序。运行时无需原始图标目录。

也可以在 PowerShell 中运行下列脚本，自动编译并在 `dist/` 生成便携目录和 ZIP。压缩包包含播放器、libmpv 和 [Bootstrap Icons 授权文件](desktop/assets/bootstrap-icons/LICENSE)。

```powershell
./tool/build_portable.ps1
```

制作 Windows x64 安装程序需要 Inno Setup 6.5 或更高版本。使用 PowerShell 7 执行 `./tool/build_installer.ps1`，脚本会先构建播放器，再生成带中英文向导的安装程序。可通过 `-Compiler` 指定 ISCC.exe 路径。

发布新版本的文件命名、校验与测试步骤见 [发布指南](docs/RELEASING.md)。

## 旧版数据

默认使用可执行文件旁的 `data/` 和 `Music/`。从上一个便携版升级时，退出旧版并保留这两个目录，再更新可执行文件。若可执行文件所在目录不可写，将回退到系统应用数据目录，Windows 下为 `%APPDATA%/com.xjh.chocolatemusic/`。

| 文件 | 用途 |
| --- | --- |
| `data/setting.json` | 配色、播放模式、音量、音质、下载目录、更新和镜像偏好 |
| `data/accountData.json` | 账号和登录状态 |
| `data/playback-state.json` | 上次播放的曲目与列表信息 |
| `data/recommendListDate.json` | 分音乐源保存的推荐内容 |
| `data/musicLibrary.db` | SQLite 曲库索引 |
| `data/*_identity.json` | 音乐平台设备身份 |

账号和设备身份文件包含私人凭据。请勿提交或随便携包分发。

## 项目结构

| 目录 | 职责 |
| --- | --- |
| [desktop/src/main.rs](desktop/src/main.rs) | GPUI Kit 窗口、Tokio 运行时、音频事件通道 |
| [desktop/src/ui](desktop/src/ui) | 原生视图、导航、播放队列、歌词、骨架屏和交互测试 |
| [desktop/src/service](desktop/src/service) | 供视图直接调用的应用服务 |
| [desktop/src/cloud](desktop/src/cloud) | 音乐源适配和账号调度 |
| [desktop/src/audio](desktop/src/audio) | libmpv 动态加载和播放事件 |
| [desktop/src/config](desktop/src/config) | JSON 配置与兼容读取 |
| [desktop/src/library](desktop/src/library) | 本地音频扫描与 SQLite 索引 |
| [desktop/src/download](desktop/src/download) | 流式下载、音频标签、封面和独立歌词 |
| [desktop/src/update](desktop/src/update) | GitHub 版本检查、下载校验、Windows 安装与回滚 |
| [crates](crates) | 共享模型、酷狗、网易云与 Subsonic 客户端 |

## 验证

```powershell
cargo fmt -p chocolatemusic --check
cargo clippy -p chocolatemusic --all-targets --no-deps --locked -- -D warnings
cargo test --workspace --locked
```

在有 libmpv 和 Windows 图形设备的环境下，可额外运行离线音频及原生窗口测试。窗口测试使用临时目录、静音 WAV 和模拟数据，将两套配色的截图分别写入 `target/ui-original/` 和 `target/ui-modern/`。

```powershell
cargo test -p chocolatemusic --lib audio:: -- --ignored --skip plays_a_real_stream
cargo test -p chocolatemusic --bin chocolatemusic render_native_pages -- --ignored --test-threads=1
cargo test -p chocolatemusic --bin chocolatemusic --features modern render_native_pages -- --ignored --test-threads=1
```

下载测试使用本机回环地址和静音样本。若已安装 FFmpeg，可额外运行以下测试，比较 MP3、FLAC、M4A、OGG、Opus、WAV 和 AAC 写入前后的解码数据，并检查封面与两份歌词。播放器本身无需安装 FFmpeg。

```powershell
cargo test --locked -p chocolatemusic --lib silent_formats_round_trip -- --ignored --nocapture
```

联网和账号相关的测试默认跳过。请使用自己获授权的音乐和服务。

## 许可与第三方组件

项目源码采用 [MIT 许可证](LICENSE)。[Bootstrap Icons](desktop/assets/bootstrap-icons/LICENSE) 保留原作者许可。播放内核及其依赖遵循各自的许可证，详见 [第三方说明](docs/THIRD_PARTY.md)。账号、可用音质、播放和下载权限取决于相应音乐服务。请勿在问题反馈、截图或日志中公开登录凭据。

## 常见问题

- **检查不到新版本**　确认当前使用的是 v1.1.0 或更新的 Windows 正式版，并检查 [版本接口](https://api.github.com/repos/XJinHui/ChocolateMusic_Rust/releases/latest) 是否能打开。调试版不会自动替换自身。
- **镜像速度慢**　镜像由第三方运营，各地区速度可能不同。下载失败后播放器会改用官方直连。下次可在设置中切回「GitHub 直连」。
- **没有声音**　请完整解压便携包，确认播放器旁有对应版本的 `libmpv-2.dll`。只下载源码无法直接启动播放器。
- **本地封面没有更新**　外部修改音乐文件后，在「本地下载」中点击「重新扫描」。若歌曲缺少封面和可用网络地址，会显示默认图。

报告问题时请附上应用版本、Windows 版本、配色、复现步骤和已脱敏的错误信息。开发者可以使用 [窗口截图脚本](tool/screenshot_window.ps1) 保存当前播放器窗口区域。脚本会将窗口带到前台，分享前请检查图片中是否包含个人信息。
