<#
.SYNOPSIS
  Fetch FFmpeg 7.1 (LGPL, shared DLLs) for wex-media, put its DLLs in
  target\release\ffmpeg\, and make the media self-test's samples with its
  ffmpeg.exe.

.PARAMETER Samples
  Where the samples go (photos, a video with a subtitle file, an MKV with
  two audio tracks and a subtitle track, a text file, and tagged songs in
  music\).
#>
param([string]$Samples = (Join-Path (Split-Path $PSScriptRoot -Parent) 'media-samples'))
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo

$work = Join-Path ($env:RUNNER_TEMP ?? $env:TEMP) 'ffmpeg-dl'
New-Item -ItemType Directory -Force $work | Out-Null
$zip = Join-Path $work 'ffmpeg.zip'
if (-not (Test-Path $zip)) {
    # BtbN's builds: the newest release that still has an LGPL shared 7.1 build
    # (the bindings are for FFmpeg 7.1's ABI: avcodec-61 and friends).
    $headers = @{ 'User-Agent' = 'wexplorer-ci'; 'Accept' = 'application/vnd.github+json' }
    if ($env:GITHUB_TOKEN) { $headers.Authorization = "Bearer $env:GITHUB_TOKEN" }
    $url = $null
    $seen = @()
    foreach ($page in 1..3) {
        $rels = $null
        for ($i = 1; $i -le 4; $i++) {
            try {
                $rels = Invoke-RestMethod "https://api.github.com/repos/BtbN/FFmpeg-Builds/releases?per_page=30&page=$page" -Headers $headers
                break
            } catch {
                if ($i -eq 4) { throw }
                "GitHub's API refused ($($_.Exception.Message)); trying again"
                Start-Sleep -Seconds (20 * $i)
            }
        }
        foreach ($r in $rels) {
            $a = $r.assets | Where-Object { $_.name -match 'win64-lgpl-shared-7\.1\.zip$' } | Select-Object -First 1
            if ($page -eq 1 -and -not $seen) { $seen = $r.assets.name }
            if ($a) { $url = $a.browser_download_url; break }
        }
        if ($url -or -not $rels) { break }
    }
    if (-not $url) {
        "No win64-lgpl-shared-7.1 build found. The newest release has:"
        $seen
        throw 'FFmpeg 7.1 LGPL build not found'
    }
    "Downloading $url"
    for ($i = 1; $i -le 4; $i++) {
        try { Invoke-WebRequest -Uri $url -OutFile $zip -UseBasicParsing; break }
        catch { if ($i -eq 4) { throw }; Start-Sleep -Seconds (2 * $i) }
    }
}
$x = Join-Path $work 'x'
if (Test-Path $x) { Remove-Item -Recurse -Force $x }
Expand-Archive $zip $x
$root = Get-ChildItem $x -Directory | Select-Object -First 1
$bin = Join-Path $root.FullName 'bin'

$dest = Join-Path $repo 'target\release\ffmpeg'
New-Item -ItemType Directory -Force $dest | Out-Null
foreach ($f in 'avutil-59.dll', 'avcodec-61.dll', 'avformat-61.dll', 'swscale-8.dll', 'swresample-5.dll',
    'avfilter-10.dll', 'avdevice-61.dll', 'ffmpeg.exe', 'ffprobe.exe') {
    Copy-Item (Join-Path $bin $f) $dest
}
Copy-Item (Join-Path $root.FullName 'LICENSE.txt') (Join-Path $dest 'LICENSE.txt')
@"
These DLLs are FFmpeg 7.1 (https://ffmpeg.org), built with only LGPL parts
(https://github.com/BtbN/FFmpeg-Builds, the lgpl-shared build). FFmpeg is
licensed under the GNU Lesser General Public License 2.1 or later; see
LICENSE.txt. wex-media loads them at run time and works with any
compatible build put here in their place; yt-dlp uses ffmpeg.exe and
ffprobe.exe to merge YouTube downloads and write their covers and tags.
FFmpeg's source:
https://ffmpeg.org/releases/ffmpeg-7.1.tar.xz
"@ | Set-Content -Encoding ascii (Join-Path $dest 'README.txt')
Get-ChildItem $dest | Format-Table Name, Length

# ---- The samples ----
$ff = Join-Path $bin 'ffmpeg.exe'
function Make([string[]]$a) {
    & $ff -hide_banner -loglevel error -y @a
    if ($LASTEXITCODE -ne 0) { throw "ffmpeg $($a -join ' ') failed" }
}
if (Test-Path $Samples) { Remove-Item -Recurse -Force $Samples }
New-Item -ItemType Directory -Force $Samples, "$Samples\music" | Out-Null
Push-Location $Samples
try {
    Make @('-f', 'lavfi', '-i', 'testsrc2=size=1600x1000', '-frames:v', '1', '-q:v', '3', 'photo.jpg')
    Make @('-f', 'lavfi', '-i', 'mandelbrot=size=1200x900', '-frames:v', '1', '-q:v', '3', 'photo2.jpg')
    Make @('-f', 'lavfi', '-i', 'smptehdbars=size=1280x720', '-frames:v', '1', 'photo.png')
    @"
1
00:00:01,000 --> 00:00:04,000
Hello from the subtitles

2
00:00:05,000 --> 00:00:09,500
A <i>second</i> line,
over two rows
"@ | Set-Content -Encoding utf8 'video.srt'
    Make @('-f', 'lavfi', '-i', 'testsrc2=size=960x540:rate=30', '-f', 'lavfi', '-i', 'sine=frequency=440:sample_rate=48000',
        '-t', '12', '-c:v', 'mpeg4', '-q:v', '4', '-c:a', 'aac', '-b:a', '128k', '-shortest', 'video.mp4')
    Make @('-f', 'lavfi', '-i', 'testsrc=size=640x360:rate=25', '-f', 'lavfi', '-i', 'sine=frequency=330:sample_rate=48000',
        '-f', 'lavfi', '-i', 'sine=frequency=660:sample_rate=48000', '-i', 'video.srt',
        '-map', '0:v', '-map', '1:a', '-map', '2:a', '-map', '3:s', '-t', '12',
        '-c:v', 'mpeg4', '-q:v', '5', '-c:a', 'aac', '-c:s', 'srt',
        '-metadata:s:a:0', 'language=eng', '-metadata:s:a:1', 'language=fra', '-metadata:s:s:0', 'language=eng', 'tracks.mkv')
    # A YouTube stand-in: the picture and the sound as separate streams.
    Make @('-i', 'video.mp4', '-an', '-c', 'copy', 'ytvideo.mp4')
    Make @('-i', 'video.mp4', '-vn', '-c', 'copy', 'ytaudio.m4a')
    $lines = @('A text file for Quick Look.', 'Second line.') + (1..60 | ForEach-Object { "Line $_ of the notes" })
    $lines | Set-Content -Encoding utf8 'notes.txt'
    # Songs: two albums by two artists, with covers in the files.
    Make @('-f', 'lavfi', '-i', 'gradients=size=600x600:c0=0x6750a4:c1=0xffd8e4', '-frames:v', '1', "$work\cover1.png")
    Make @('-f', 'lavfi', '-i', 'gradients=size=600x600:c0=0x006a6a:c1=0xcce8e7', '-frames:v', '1', "$work\cover2.png")
    $songs = @(
        @{ f = '01 Morning.m4a'; t = 'Morning'; a = 'Wex Band'; al = 'First Light'; g = 'Electronic'; n = 1; hz = 392; c = 'cover1' },
        @{ f = '02 Noon.m4a'; t = 'Noon'; a = 'Wex Band'; al = 'First Light'; g = 'Electronic'; n = 2; hz = 440; c = 'cover1' },
        @{ f = '03 Evening.m4a'; t = 'Evening'; a = 'Wex Band'; al = 'First Light'; g = 'Electronic'; n = 3; hz = 494; c = 'cover1' },
        @{ f = 'Tide.m4a'; t = 'Tide'; a = 'The Second Artist'; al = 'Open Water'; g = 'Ambient'; n = 1; hz = 262; c = 'cover2' }
    )
    foreach ($s in $songs) {
        Make @('-f', 'lavfi', '-i', "sine=frequency=$($s.hz):sample_rate=44100:duration=8", '-i', "$work\$($s.c).png",
            '-map', '0:a', '-map', '1:v', '-c:a', 'aac', '-b:a', '96k', '-c:v', 'png', '-disposition:v:0', 'attached_pic',
            '-metadata', "title=$($s.t)", '-metadata', "artist=$($s.a)", '-metadata', "album=$($s.al)",
            '-metadata', "album_artist=$($s.a)", '-metadata', "genre=$($s.g)", '-metadata', "track=$($s.n)",
            '-metadata', 'date=2026', "music\$($s.f)")
    }
}
finally { Pop-Location }
Get-ChildItem -Recurse -File $Samples | ForEach-Object { "{0,-28} {1,10}" -f $_.FullName.Substring($Samples.Length + 1), $_.Length }
