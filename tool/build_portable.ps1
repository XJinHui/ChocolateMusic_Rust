# 在仓库目录下生成 Windows 便携包。-Modern 编译蓝紫配色。
param([switch]$Modern)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).ProviderPath
Push-Location -LiteralPath $root
try {
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw '读取工作区失败' }
    $version = ($metadata.packages | Where-Object { $_.name -eq 'chocolatemusic' }).version
    $arch = switch ($env:PROCESSOR_ARCHITECTURE) {
        'AMD64' { 'x64' }
        'ARM64' { 'arm64' }
        default { $env:PROCESSOR_ARCHITECTURE }
    }
    $name = "ChocolateMusic-$version-gpui-windows-$arch"
    $palette = @()
    if ($Modern) {
        $name += '-modern'
        $palette = @('--features','modern')
    }
    $release = Join-Path $metadata.target_directory 'release'
    $exe = Join-Path $release 'chocolatemusic.exe'
    $mpv = Join-Path $root 'desktop/libmpv/libmpv-2.dll'
    if (!(Test-Path -LiteralPath $mpv -PathType Leaf)) { throw '缺少 desktop/libmpv/libmpv-2.dll' }
    cargo build --release --locked -p chocolatemusic @palette
    if ($LASTEXITCODE -ne 0) { throw '编译失败' }

    $dest = Join-Path $root "dist/$name"
    New-Item -ItemType Directory -Force -Path $dest | Out-Null
    Copy-Item -LiteralPath $exe, $mpv -Destination $dest -Force
    $license = Join-Path $dest 'Bootstrap-Icons-LICENSE.txt'
    Copy-Item -LiteralPath (Join-Path $root 'desktop/assets/bootstrap-icons/LICENSE') -Destination $license -Force
    # 只使用明确列出的文件，避免打包试运行时写入的个人数据。
    Compress-Archive -LiteralPath $exe, $mpv, $license -DestinationPath "$dest.zip" -Force
    Write-Output "$dest.zip"
}
finally {
    Pop-Location
}
