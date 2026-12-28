# 发布 Windows 安装版与便携版

1. 在 `desktop/Cargo.toml` 更新应用版本，执行 `cargo check -p chocolatemusic` 同步锁文件。Windows 版本资源和设置页从同一版本号生成。
2. 在 `docs/releases/v版本号.md` 编写更新说明，确认 `desktop/libmpv/libmpv-2.dll` 与目标架构匹配。不要在源码中提交动态库、个人配置和用户下载。
3. 按 README 执行测试。额外验证安装助手和回滚可执行 `cargo test -p chocolatemusic --lib update::tests --locked`。
4. 安装 Inno Setup 6.5 或更新版本，在仓库根目录使用 PowerShell 7 执行以下命令构建安装版、两个兼容旧更新器的便携包，并生成校验清单。

```powershell
$ErrorActionPreference = 'Stop'
$version = ((cargo metadata --no-deps --locked --format-version 1 | ConvertFrom-Json).packages | Where-Object name -eq 'chocolatemusic').version
$tag = "v$version"
./tool/build_portable.ps1 -Modern
./tool/build_portable.ps1
./tool/build_installer.ps1 -SkipBuild
$base = "dist/ChocolateMusic-$version-gpui-windows-x64"
$packages = @("$base.zip", "$base-modern.zip", "dist/ChocolateMusic-$version-windows-x64-setup.exe")
$packages | ForEach-Object {
    $file = Get-FileHash -LiteralPath $_ -Algorithm SHA256
    "$($file.Hash.ToLowerInvariant())  $([IO.Path]::GetFileName($file.Path))"
} | Set-Content -LiteralPath dist/SHA256SUMS.txt -Encoding ascii
```

5. 在独立目录验证安装、覆盖安装、启动及卸载，核对两套配色切换与数据保留，再确认两个 ZIP 均可独立启动。将源码、锁文件、版本说明推送至 GitHub 仓库的 `main` 分支，再从该提交发布稳定版。

```powershell
git tag -a $tag -m "Chocolate Music $tag"
git push origin $tag
gh release create $tag @packages dist/SHA256SUMS.txt --verify-tag --latest --title "巧克力音乐 $tag" --notes-file "docs/releases/$tag.md"
gh api repos/XJinHui/ChocolateMusic_Rust/releases/latest --jq '.assets[] | [.name, .size, .digest]'
```

自动更新器读取官方 `releases/latest`，因此须将正式发行设为 Latest，保留两个 ZIP 的命名规则，并核对 GitHub 返回的摘要。安装助手只接受这三个根目录文件。

- `chocolatemusic.exe`
- `libmpv-2.dll`
- `Bootstrap-Icons-LICENSE.txt`

变更压缩包布局前需要先发布兼容旧布局的更新器。程序退出后通过系统自带 Windows PowerShell 安装，不请求提权。若文件被占用，助手会尝试回滚并保留暂存目录供排查。
