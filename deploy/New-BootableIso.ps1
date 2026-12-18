<#
.SYNOPSIS
  Write a folder to a bootable ISO (UEFI and BIOS) with Windows' own IMAPI2,
  for machines without the Windows ADK's oscdimg.

.DESCRIPTION
  The ISO has a UDF file system, as Microsoft's own Windows ISOs do, so
  files of any size fit (install.wim is over 4 GB), and El Torito boot
  entries for BIOS and UEFI: the boot images passed in.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$OutIso,
    [string]$Label = 'WEXPLORER',
    [string]$BiosBoot,
    [string]$EfiBoot
)

$ErrorActionPreference = 'Stop'

if (-not ('Wex.IsoWriter' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Reflection;
namespace Wex {
    public static class IsoWriter {
        // IMAPI2 wants the boot entries as a SAFEARRAY of VT_DISPATCH
        // VARIANTs; PowerShell would hand it wrappers it cannot use.
        public static void SetBootOptions(object fsi, object[] options) {
            var arr = new object[options.Length];
            for (int i = 0; i < options.Length; i++) arr[i] = new DispatchWrapper(options[i]);
            fsi.GetType().InvokeMember("BootImageOptionsArray", BindingFlags.SetProperty, null, fsi, new object[] { arr });
        }

        // Copy IMAPI2's result stream to a file.
        public static void Save(object stream, string path, int blockSize, long blocks) {
            var s = (IStream)stream;
            var buf = new byte[blockSize * 512];
            IntPtr read = Marshal.AllocHGlobal(8);
            try {
                using (var o = new FileStream(path, FileMode.Create, FileAccess.Write, FileShare.None, 1 << 20)) {
                    long left = blocks * blockSize;
                    while (left > 0) {
                        int want = (int)Math.Min(buf.Length, left);
                        s.Read(buf, want, read);
                        int got = Marshal.ReadInt32(read);
                        if (got <= 0) throw new IOException("the image stream ended early");
                        o.Write(buf, 0, got);
                        left -= got;
                    }
                }
            } finally {
                Marshal.FreeHGlobal(read);
            }
        }
    }
}
'@
}

function New-BootOptions([string]$File, [int]$Platform) {
    # IMAPI2 takes the boot image as a COM stream.
    $stream = New-Object -ComObject ADODB.Stream
    $stream.Open()
    $stream.Type = 1 # binary
    $stream.LoadFromFile((Resolve-Path $File).Path)
    $boot = New-Object -ComObject IMAPI2FS.BootOptions
    $boot.AssignBootImage($stream)
    $boot.PlatformId = $Platform # 0: BIOS (x86), 0xEF: UEFI
    $boot.Emulation = 0          # no emulation
    $boot.Manufacturer = 'wexplorer'
    $boot
}

$bytes = (Get-ChildItem -Recurse -File -Force $Source | Measure-Object Length -Sum).Sum
$Source = (Resolve-Path $Source).Path

function New-Image([int]$FileSystems) {
    $fsi = New-Object -ComObject IMAPI2FS.MsftFileSystemImage
    $fsi.ChooseImageDefaultsForMediaType(13) # DVD+RW dual layer; the size is not limited by it
    $fsi.FileSystemsToCreate = $FileSystems
    $fsi.UDFRevision = 0x102
    $fsi.VolumeName = $Label
    $options = @()
    if ($BiosBoot) { $options += New-BootOptions $BiosBoot 0 }
    if ($EfiBoot) { $options += New-BootOptions $EfiBoot 0xEF }
    if ($options.Count -gt 1) {
        try {
            [Wex.IsoWriter]::SetBootOptions($fsi, [object[]]@($options | ForEach-Object { $_.psobject.BaseObject }))
        } catch {
            Write-Warning "two boot entries refused ($($_.Exception.Message)); the ISO boots on UEFI only"
            $fsi.BootImageOptions = $options[-1]
        }
    } elseif ($options.Count -eq 1) {
        $fsi.BootImageOptions = $options[0]
    }
    $fsi.Root.AddTree($Source, $false)
    $fsi.CreateResultImage()
}

# UDF only, as Microsoft's own Windows ISOs are (oscdimg -u2): IMAPI2's ISO 9660
# and Joliet refuse any file over about 2 GB as "too big" (0xC0AAB132), and
# install.wim is bigger. Firmware boots through El Torito, and Windows Setup
# reads UDF.
try {
    $result = New-Image 4
} catch {
    Write-Warning "IMAPI2 refused a UDF-only image ($($_.Exception.Message)); trying ISO 9660 + Joliet + UDF (every file must be under 2 GB)"
    $result = New-Image 7
}
[Wex.IsoWriter]::Save($result.ImageStream, [IO.Path]::GetFullPath($OutIso), $result.BlockSize, $result.TotalBlocks)
Write-Host ("Wrote {0}: {1:n0} blocks" -f $OutIso, $result.TotalBlocks)
