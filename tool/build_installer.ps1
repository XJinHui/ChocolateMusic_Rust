# Windows x64 安装包。默认先构建一次包含两套配色的播放器。
param([switch]$SkipBuild, [string]$Compiler)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).ProviderPath
Push-Location -LiteralPath $root
try {
    if ($env:PROCESSOR_ARCHITECTURE -ne 'AMD64') { throw '安装包仅支持 Windows x64 构建' }
    if (!$Compiler) {
        $command = Get-Command 'ISCC.exe' -ErrorAction SilentlyContinue
        $Compiler = @(
            $command.Source
            (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe')
            (Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe')
        ) | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
    }
    if (!$Compiler) { throw '请安装 Inno Setup 6.5 或更高版本，或使用 -Compiler 指定 ISCC.exe 路径' }
    if (!$SkipBuild) { & (Join-Path $PSScriptRoot 'build_portable.ps1') }
    $metadata = cargo metadata --no-deps --locked --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0) { throw '读取工作区失败' }
    $version = ($metadata.packages | Where-Object name -eq 'chocolatemusic').version
    $exe = Get-Item -LiteralPath "dist\ChocolateMusic-$version-gpui-windows-x64\chocolatemusic.exe"
    if ($exe.VersionInfo.ProductVersion -ne $version) { throw '播放器版本与项目版本不匹配' }

    # 向导插图从项目图标生成，便于替换应用图标时同步更新。
    Add-Type -AssemblyName System.Drawing
    $art = New-Item -ItemType Directory -Force -Path (Join-Path $root 'target/installer-art')
    $logo = [Drawing.Image]::FromFile((Join-Path $root 'desktop/icons/icon.png'))
    try {
        foreach ($asset in @('wizard','logo')) {
            $large = $asset -eq 'wizard'
            $width = if ($large) {492} else {165}
            $height = if ($large) {942} else {165}
            $bmp = [Drawing.Bitmap]::new($width, $height, [Drawing.Imaging.PixelFormat]::Format24bppRgb)
            $canvas = [Drawing.Graphics]::FromImage($bmp)
            try {
                $canvas.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                $canvas.Clear([Drawing.Color]::White)
                if ($large) {
                    $brush = [Drawing.Drawing2D.LinearGradientBrush]::new(
                        [Drawing.Rectangle]::new(0,0,$width,$height),
                        [Drawing.Color]::FromArgb(231,243,255), [Drawing.Color]::FromArgb(204,209,251), 65.0)
                    try { $canvas.FillRectangle($brush,0,0,$width,$height) } finally { $brush.Dispose() }
                    $canvas.DrawImage($logo,102,300,288,288)
                } else {
                    $canvas.DrawImage($logo,6,6,153,153)
                }
                $bmp.Save((Join-Path $art.FullName "$asset.bmp"),[Drawing.Imaging.ImageFormat]::Bmp)
            } finally { $canvas.Dispose(); $bmp.Dispose() }
        }
    } finally { $logo.Dispose() }
    & $Compiler "/DAppVersion=$version" 'tool\installer\ChocolateMusic.iss'
    if ($LASTEXITCODE -ne 0) { throw '生成安装程序失败' }
    Write-Output (Join-Path $root "dist\ChocolateMusic-$version-windows-x64-setup.exe")
} finally { Pop-Location }
