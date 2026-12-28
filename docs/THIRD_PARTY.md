# 第三方组件

- [Bootstrap Icons](https://github.com/twbs/icons) 的 SVG 图标遵循 [MIT 许可证](../desktop/assets/bootstrap-icons/LICENSE)。便携包内附 `Bootstrap-Icons-LICENSE.txt`。
- 播放器运行时动态加载 [mpv](https://github.com/mpv-player/mpv)。v1.1.0 Windows x64 便携包所用 `libmpv-2.dll` 报告版本为 `v0.36.0-403-g652a1dd907`，对应 [上游源码](https://github.com/mpv-player/mpv/tree/652a1dd907) 和 [许可说明](https://github.com/mpv-player/mpv/blob/652a1dd907/Copyright)。该二进制由项目提供，独立于本项目的 MIT 许可。分发时请核对实际构建选项及其依赖的许可要求。
- Rust 依赖版本记录在 [Cargo.lock](../Cargo.lock)。可使用 `cargo metadata --locked --format-version 1` 查看依赖清单与许可信息。
- 各音乐平台的商标、标识、歌曲、歌词和专辑图片归各自权利人所有。本项目不随软件提供音乐曲库。
- Windows 安装向导使用 [Inno Setup](https://jrsoftware.org/isinfo.php)，简体中文语言文件来自 [Inno Setup 官方仓库](https://github.com/jrsoftware/issrc/blob/main/Files/Languages/ChineseSimplified.isl)，保留[原始许可](../tool/installer/Inno-LICENSE.txt)及翻译者署名。
