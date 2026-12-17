# 配布物を dist\ に作る。
#
#   pwsh -File package.ps1            公開版: dist\EasyAudioStreamer-<版>-win64.zip (exe と ffmpeg と説明・ライセンス)
#                                             dist\EasyAudioStreamer-<版>-src.zip   (公開してよいソースだけ)
#   pwsh -File package.ps1 -Private   身内配布版 (private\servers.rs のサーバーを一覧に出す):
#                                             dist\EasyAudioStreamer-private-<版>-win64.zip (ソースは作らない)
#
# 同梱する ffmpeg (ffmpeg.exe・LICENSE・README.txt) は -FfmpegDir のフォルダから写す。
# 指定しなければ、このフォルダの ffmpeg\ (無ければ、元の Electron 版のソースの resources\ffmpeg\) を使う。
# ffmpeg は https://www.gyan.dev/ffmpeg/builds/ の release essentials (GPL) の zip の bin\ffmpeg.exe と、LICENSE・README.txt を置く。
param(
    [switch]$Private,
    [string]$FfmpegDir
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$version = (Select-String -Path 'Cargo.toml' -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
if (-not $FfmpegDir) {
    $FfmpegDir = @((Join-Path $PSScriptRoot 'ffmpeg'), (Join-Path $PSScriptRoot '..\sourcecode_v1\resources\ffmpeg')) |
        Where-Object { Test-Path (Join-Path $_ 'ffmpeg.exe') } | Select-Object -First 1
}
if (-not $FfmpegDir -or -not (Test-Path (Join-Path $FfmpegDir 'ffmpeg.exe'))) {
    throw "ffmpeg.exe が見つかりません。ffmpeg\ に ffmpeg.exe・LICENSE・README.txt を置くか、-FfmpegDir で指定してください"
}

# exe に、作った人の PC のフォルダの名前 (ユーザー名・このフォルダの場所) が入らないよう、ソースの場所を書き換えてビルドする。
# 開発中のビルドと設定が違うので、target\dist に分けて作る
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
# 複数あてはまるときは後のものが使われるので、広いものから順に
$env:RUSTFLAGS = @(
    "--remap-path-prefix=$env:USERPROFILE=/user",
    "--remap-path-prefix=$rustupHome=/rustup",
    "--remap-path-prefix=$cargoHome=/cargo",
    "--remap-path-prefix=$PSScriptRoot=/build"
) -join ' '
$targetDir = Join-Path $PSScriptRoot 'target\dist'
$features = if ($Private) { @('--features', 'private') } else { @() }
cargo build --release --target-dir $targetDir @features
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
$exe = Join-Path $targetDir 'release\EasyAudioStreamer.exe'

# 念のため、ユーザーのフォルダ・このフォルダの場所が exe に残っていないか確かめる
$bytes = [System.IO.File]::ReadAllBytes($exe)
$text = [System.Text.Encoding]::Latin1.GetString($bytes)
foreach ($leak in @($env:USERPROFILE, $PSScriptRoot, (Split-Path $PSScriptRoot -Parent))) {
    foreach ($form in @($leak, $leak.Replace('\', '/'), $leak.Replace('\', '\\'))) {
        if ($text.IndexOf($form, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
            throw "exe に PC のフォルダの名前が残っています: $form"
        }
    }
}

$name = if ($Private) { "EasyAudioStreamer-private-$version" } else { "EasyAudioStreamer-$version" }
$dist = Join-Path $PSScriptRoot "dist\EasyAudioStreamer"
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force (Join-Path $dist 'ffmpeg') | Out-Null
Copy-Item $exe $dist
Copy-Item 'LICENSE' $dist
Copy-Item 'resources\README-dist.txt' (Join-Path $dist 'README.txt')
foreach ($f in 'ffmpeg.exe', 'LICENSE', 'README.txt') {
    Copy-Item (Join-Path $FfmpegDir $f) (Join-Path $dist 'ffmpeg')
}

# exe に入っている Rust のクレートのライセンスの文書
New-Item -ItemType Directory -Force (Join-Path $dist 'licenses') | Out-Null
$meta = Join-Path ([System.IO.Path]::GetTempPath()) 'easy-audio-streamer-metadata.json'
cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc | Out-File -Encoding utf8NoBOM $meta
if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed' }
node tools/third_party.js $meta --out (Join-Path $dist 'licenses\THIRD-PARTY-LICENSES.txt')
if ($LASTEXITCODE -ne 0) { throw 'third_party.js failed' }
Remove-Item $meta

$binZip = Join-Path $PSScriptRoot "dist\$name-win64.zip"
Compress-Archive -Force -Path $dist -DestinationPath $binZip
Get-Item $binZip | Select-Object FullName, Length

# ソース (公開版のときだけ)。決めたものだけを入れる (target・dist・ffmpeg・private\servers.rs は入れない)
if (-not $Private) {
    $stage = Join-Path ([System.IO.Path]::GetTempPath()) "easy-audio-streamer-src-$version"
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    $top = Join-Path $stage "easy-audio-streamer-$version"
    $files = @('.gitignore', 'Cargo.toml', 'Cargo.lock', 'build.rs', 'LICENSE', 'README.md', 'package.ps1', 'private\servers.example.rs')
    foreach ($dir in 'src', 'tests', 'tools', 'resources') {
        $files += Get-ChildItem -Recurse -File $dir | ForEach-Object { [System.IO.Path]::GetRelativePath($PSScriptRoot, $_.FullName) }
    }
    foreach ($f in $files) {
        $dst = Join-Path $top $f
        New-Item -ItemType Directory -Force (Split-Path $dst) | Out-Null
        Copy-Item $f $dst
    }
    $srcZip = Join-Path $PSScriptRoot "dist\EasyAudioStreamer-$version-src.zip"
    Compress-Archive -Force -Path $top -DestinationPath $srcZip
    Remove-Item -Recurse -Force $stage
    Get-Item $srcZip | Select-Object FullName, Length
}
