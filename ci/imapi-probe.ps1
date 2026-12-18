# Diagnostic: which IMAPI2 settings accept a full-size (5+ GB) image.
$ErrorActionPreference = 'Stop'
$t = Join-Path $env:RUNNER_TEMP 'probe'
New-Item -ItemType Directory -Force "$t\a\sources", "$t\b\sources", "$t\c\sources" | Out-Null
foreach ($k in 1..2) { fsutil file createnew "$t\a\sources\p$k.swm" 2800000000 | Out-Null }
foreach ($k in 1..6) { fsutil file createnew "$t\b\sources\p$k.swm" 950000000 | Out-Null }
fsutil file createnew "$t\c\sources\install.wim" 5600000000 | Out-Null
$efi = 'C:\Windows\Boot\DVD\EFI\en-US\efisys.bin'
function Try-Image($dir, $media, $fs, $cap, $boot) {
    $r = 'ok'
    try {
        $fsi = New-Object -ComObject IMAPI2FS.MsftFileSystemImage
        $fsi.ChooseImageDefaultsForMediaType($media)
        $before = $fsi.FreeMediaBlocks
        $fsi.FileSystemsToCreate = $fs
        if ($fs -band 4) { $fsi.UDFRevision = 0x102 }
        if ($cap -ne $null) { $fsi.FreeMediaBlocks = $cap }
        if ($boot) {
            $s = New-Object -ComObject ADODB.Stream; $s.Open(); $s.Type = 1; $s.LoadFromFile($efi)
            $b = New-Object -ComObject IMAPI2FS.BootOptions; $b.AssignBootImage($s); $b.PlatformId = 0xEF; $b.Emulation = 0
            $fsi.BootImageOptions = $b
        }
        $fsi.Root.AddTree($dir, $false)
        $res = $fsi.CreateResultImage()
        $r = "ok ($($res.TotalBlocks) blocks)"
    } catch { $r = "FAIL $($_.Exception.Message -replace '\s+', ' ')" }
    Write-Host ("{0} media={1} fs={2} cap={3} default={4} boot={5}: {6}" -f (Split-Path $dir -Leaf), $media, $fs, $cap, $before, $boot, $r)
}
foreach ($dir in "$t\a", "$t\b", "$t\c") {
    foreach ($fs in 7, 4, 3, 5, 6) {
        foreach ($media in 13, 18) {
            foreach ($cap in @($null, 0, 3500000)) { Try-Image $dir $media $fs $cap $true }
        }
    }
}
