# 由 Rust 内嵌，在播放器关闭后替换白名单中的文件。无需管理员权限。
$ErrorActionPreference = 'Stop'
$stage = [IO.Path]::GetFullPath($env:CM_STAGE)
$root = [IO.Path]::GetDirectoryName($stage)
if ([IO.Path]::GetFileName($stage) -notmatch '^\.chocolate-update-[a-zA-Z0-9_-]+$') { throw 'Invalid staging directory' }
$zip = [IO.Path]::Combine($stage, 'update.zip')
$names = @('Bootstrap-Icons-LICENSE.txt', 'libmpv-2.dll', 'chocolatemusic.exe')
$changed = @()
$success = $false
$log = [IO.Path]::Combine($root, 'ChocolateMusic-update-error.log')
try {
    $player = Get-Process -Id ([int]$env:CM_PARENT) -ErrorAction SilentlyContinue
    if ($player -and !$player.WaitForExit(120000)) { throw 'The player is still running' }
    Add-Type -AssemblyName System.IO.Compression
    $stream = [IO.File]::OpenRead($zip)
    try {
        $hash = (Get-FileHash -Algorithm SHA256 -InputStream $stream).Hash
        if ($hash -ne $env:CM_DIGEST) { throw 'Invalid release digest' }
        $stream.Position = 0
        $archive = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read, $true)
        try {
            if ($archive.Entries.Count -ne $names.Count) { throw 'Unexpected archive contents' }
            foreach ($name in $names) {
                $entry = $archive.GetEntry($name)
                if (!$entry -or $entry.Length -lt 1 -or $entry.Length -gt 256MB) { throw 'Invalid release entry' }
                $dest = [IO.File]::Open([IO.Path]::Combine($stage, $name), [IO.FileMode]::CreateNew)
                try {
                    $inputStream = $entry.Open()
                    try { $inputStream.CopyTo($dest) } finally { $inputStream.Dispose() }
                    if ($dest.Length -ne $entry.Length) { throw 'Incomplete release entry' }
                } finally { $dest.Dispose() }
            }
        } finally { $archive.Dispose() }
    } finally { $stream.Dispose() }

    foreach ($name in $names) {
        $target = [IO.Path]::Combine($root, $name)
        $source = [IO.Path]::Combine($stage, $name)
        $backup = [IO.Path]::Combine($stage, $name + '.bak')
        if ([IO.File]::Exists($target)) {
            [IO.File]::Replace($source, $target, $backup)
        } else {
            [IO.File]::Move($source, $target)
        }
        $changed += $name
    }
    $success = $true
} catch {
    $failure = $_.Exception.Message
    [array]::Reverse($changed)
    foreach ($name in $changed) {
        $target = [IO.Path]::Combine($root, $name)
        $backup = [IO.Path]::Combine($stage, $name + '.bak')
        try {
            if ([IO.File]::Exists($backup)) { [IO.File]::Copy($backup, $target, $true) }
            else { [IO.File]::Delete($target) }
        } catch { $failure += ' / Rollback: ' + $_.Exception.Message }
    }
    [IO.File]::WriteAllText($log, $failure)
}
if ($success) {
    # 仅清理本次暂存文件。未知文件或用户数据从不参与替换和清理。
    try {
        foreach ($name in $names) { [IO.File]::Delete([IO.Path]::Combine($stage, $name + '.bak')) }
        [IO.File]::Delete($zip)
        [IO.Directory]::Delete($stage, $false)
        [IO.File]::Delete($log)
    } catch { }
}
if ($env:CM_RESTART -eq '1' -and $success) {
    Start-Process -FilePath ([IO.Path]::Combine($root, 'chocolatemusic.exe')) -WorkingDirectory $root -WindowStyle Normal
}
if (!$success) { exit 1 }
