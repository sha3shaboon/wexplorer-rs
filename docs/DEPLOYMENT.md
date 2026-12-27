# Deploying wexplorer

There are four ways to make wexplorer the shell, from lightest to most
complete:

| Way | For | Undo |
|---|---|---|
| `scripts\try-now.cmd` (double-click) or `try-now.ps1` | Trying it in your current session. Nothing is changed for good. | Sign out, or *Switch to Windows Explorer* in the taskbar menu |
| **`wexplorer-setup.exe`** | A Windows that is already installed and running: you, or every account, get wexplorer at the next sign-in | Settings > Apps > wexplorer > Uninstall, or `wexplorer-setup --uninstall` |
| **`deploy\wexplorer-iso.cmd`** (`Build-WexplorerIso.ps1`) | New installs: patch any Windows 11 ISO so the Windows it installs starts with wexplorer from the first sign-in | The same Settings > Apps entry |
| `deploy\Add-Wexplorer.ps1` | Any offline Windows: a mounted WIM or VHD, another disk, an MDT or ConfigMgr step | The same Settings > Apps entry |

explorer.exe is never removed. If the shell crashes three times within a
minute, wexplorer's supervisor starts explorer.exe instead, and Ctrl+Shift+Esc
(Task Manager, *Run new task*, `explorer.exe`) always gets you the old shell.

## On a running Windows: wexplorer-setup.exe

`wexplorer-setup.exe` is one 2.9 MB file with `wexplorer.exe` built into it. Double-click it and choose:

- **Install for everyone.** Every account on the PC gets wexplorer. Windows
  asks for administrator rights once.
- **Install for me only.** Only your account changes, and no administrator
  rights are needed.
- **Uninstall.** This button appears once wexplorer is installed.

When it finishes, it offers to sign you out so that the new shell starts.

What each choice changes:

| | For everyone | For me only |
|---|---|---|
| Files | `C:\Program Files\wexplorer\`: `wexplorer.exe`, `wexplorer-setup.exe`, the other programs (`wex-taskmgr.exe`, `wex-media.exe`, `wex-search.exe`, `wex-downloads.exe`, `wex-lock.exe`, `wex_credprov.dll`), `scripts\`, `VERSION.txt` | `%LOCALAPPDATA%\Programs\wexplorer\` (the same files) |
| Shell | `HKLM\...\Winlogon\Shell`. The shell it replaces is kept in `HKLM\SOFTWARE\wexplorer` and given back on uninstall. | `HKCU\...\Winlogon\Shell` |
| Starting config | `C:\ProgramData\wexplorer\config.toml` for every new account (an existing one is kept) | Created by wexplorer on first start |
| Folders open in wexplorer | For you and for every new account (the Default user profile) | For you |
| Settings > Apps | `HKLM\...\Uninstall\wexplorer` | `HKCU\...\Uninstall\wexplorer` |

- **Updating.** Run a newer setup and choose the same option. Files that
  are in use, because wexplorer is your shell right now, are renamed out
  of the way and deleted later. The new version starts at the next
  sign-in.
- **Uninstalling** gives the shell back to explorer.exe and removes the
  folder handler and the files. Anything in use is deleted at the next
  restart (or, for a per-account install, at the next sign-in). The
  machine config is removed if you never changed it. Your own
  `%APPDATA%\wexplorer\config.toml` is kept.

From a script:

```bat
wexplorer-setup --install [--all-users | --user] [--quiet] [--no-folders] [--sign-out]
wexplorer-setup --uninstall [--quiet] [--sign-out]
wexplorer-setup --status
```

The exit code is 0 when it is done, 1 when it fails, 2 for a usage error
and 1223 when administrator rights were declined. `--status` returns 3
when wexplorer is not installed. `wexplorer-setup` is a windowed program,
so a script must wait for it explicitly. Its output goes to wherever
standard output is redirected:

```powershell
$p = Start-Process .\wexplorer-setup.exe -ArgumentList '--install','--quiet' -Wait -PassThru -RedirectStandardOutput setup.log
$p.ExitCode
```

In cmd, use `start /wait wexplorer-setup.exe --install --quiet` and read
`%ERRORLEVEL%`.

`wexplorer-setup.exe` without `wexplorer.exe` inside it, as built by a
plain `cargo build`, installs the `wexplorer.exe` next to it. To build the
one-file version:

```powershell
cargo build --release -p wexplorer -p wex-taskmgr
$env:WEX_EMBED_EXE = "$PWD\target\release\wexplorer.exe"
$env:WEX_EMBED_TASKMGR = "$PWD\target\release\wex-taskmgr.exe"
cargo build --release -p wexplorer-setup
```

## winget

Every release carries the three winget manifests for its version
(`sha3shaboon.wexplorer.yaml`, `.installer.yaml` and `.locale.en-US.yaml`),
written by [ci/winget.sh](../ci/winget.sh). The installer is the release
zip, with `wexplorer-setup.exe` inside it run silently: `--install --user
--quiet` for one account, or `--install --quiet` for every account, which
asks for administrator rights itself.

The package isn't in the winget catalogue until someone submits it. To do
that, check the manifests with `winget validate --manifest <folder>` and
try them with `winget install --manifest <folder>` on a Windows 11 PC or
VM. Then open a pull request to
[microsoft/winget-pkgs](https://github.com/microsoft/winget-pkgs) that adds
them under `manifests/s/sha3shaboon/wexplorer/<version>/`. Once it's merged:

```powershell
winget install sha3shaboon.wexplorer                 # for your account
winget install sha3shaboon.wexplorer --scope machine # for everyone
```

## A Windows ISO with wexplorer

The patcher works on any Windows 11 ISO, including later releases than
today's. It changes only what every release has in common:

- **The install image, in whatever form it comes:**
  - `sources\install.wim` (the ISOs from microsoft.com);
  - `install.esd` (the Media Creation Tool);
  - split `install*.swm` parts.
- **Each chosen edition.** It is mounted with DISM and gets wexplorer
  through `Add-Wexplorer.ps1`. Setup, WinPE and the boot files stay as
  they are, so Secure Boot and the media's boot chain keep working.
- **The boot entries of the new ISO are the source ISO's own.** The El
  Torito boot catalog says which of the media's boot files the source
  used: `efisys.bin`, the 2023-signed `efisys_EX.bin`, `etfsboot.com`, and
  so on. The new ISO uses the same files. ARM64 media, which boot on UEFI
  only, are handled the same way.
- **Each edition's architecture** comes from its own `ntdll.dll`.
  - x64 editions get `wexplorer.exe`.
  - ARM64 editions get `-ExeArm64` if you pass it, else the x64 build,
    which runs under emulation.
  - 32-bit editions (only on Windows 10 media) are left as they are.
- **An ISO it already patched** can be patched again. The wexplorer in it
  is replaced.

### The easy way

1. Download a Windows 11 ISO from microsoft.com/software-download/windows11.
2. Unzip the wexplorer release.
3. Double-click `deploy\wexplorer-iso.cmd`, or drop the ISO on it.

It asks for administrator rights, then for the ISO (if you didn't drop
one), the editions to patch and whether to add the example answer file.
It writes `<name>-wexplorer.iso` next to the source ISO.

### From PowerShell

```powershell
.\deploy\Build-WexplorerIso.ps1 -SourceIso Win11_25H2_English_x64.iso
.\deploy\Build-WexplorerIso.ps1 -SourceIso E:\ -OutIso D:\Win11-Pro-wexplorer.iso `
    -Edition '*Pro' -OnlySelected -Unattend .\deploy\autounattend.xml
```

| Parameter | |
|---|---|
| `-SourceIso` | The ISO, or a folder or drive with its files (a mounted ISO, a Media Creation Tool USB stick) |
| `-OutIso` | Default: `<source>-wexplorer.iso` next to the source |
| `-Edition '*Pro'` | Editions by name, wildcards allowed. Index numbers differ between releases; names do not. |
| `-Index 6` | Editions by index (`Get-WindowsImage -ImagePath ...\install.wim`) |
| `-OnlySelected` | Leave the other editions out of the new ISO (smaller and faster) |
| `-Exe`, `-ExeArm64` | The `wexplorer.exe` builds to add. The default is the one next to the script or the repository's build. |
| `-Config my.toml` | Every new account's starting config |
| `-Unattend file.xml` | Put at the ISO's root as `autounattend.xml` |
| `-AddFiles @{ 'C:\src' = 'path\in\image' }` | Extra files for each edition |
| `-WorkDir` | Default: the drive with the most free space. It needs about three times the ISO's size. |
| `-IsoTool auto/oscdimg/imapi` | How the ISO is written (see below) |
| `-NoPrompt` | Boot straight into Setup on UEFI, without "Press any key" |
| `-KeepFirstLogonAnimation`, `-NoFolderHandler` | Leave those two changes out |
| `-Interactive` | Ask for what is missing (what `wexplorer-iso.cmd` uses) |

It needs an elevated PowerShell (Windows PowerShell 5.1 or PowerShell 7)
on Windows 10 or 11. It takes 10 to 30 minutes, mostly DISM saving each
edition. Then write the ISO to a USB stick with Rufus, or boot it in a VM,
and install Windows as usual. The first sign-in comes up in wexplorer.

### What goes into each edition

`deploy\Add-Wexplorer.ps1` makes these changes:

- **`C:\Program Files\wexplorer\`:** `wexplorer.exe` and, when they are
  next to it (or freshly built), `wexplorer-setup.exe`, `wex-taskmgr.exe`,
  `wex-media.exe` with `ffmpeg\`, `wex-search.exe`, `wex-downloads.exe`,
  `wex-lock.exe` and `wex_credprov.dll`; then `scripts\` and `VERSION.txt`.
- **`C:\Windows\Setup\Scripts\SetupComplete.cmd`:** one line that runs
  `wexplorer-setup.exe --elevated-install` at the end of Windows setup, as
  SYSTEM, before anyone signs in. It registers what an offline image
  cannot: the file search and lock screen services and the download
  manager's browser hosts. It reports to
  `C:\ProgramData\wexplorer\first-boot.log`. An existing
  `SetupComplete.cmd` keeps its lines; ours is added once. Windows skips
  this file on some OEM-keyed installs: run `wexplorer-setup.exe` once
  by hand there.
- **`C:\ProgramData\wexplorer\config.toml`:** every new account's starting
  config. Each account then gets its own copy in `%APPDATA%\wexplorer\`.
- **`HKLM\...\Winlogon\Shell`:** set to
  `"C:\Program Files\wexplorer\wexplorer.exe"`.
- **`HKLM\...\Policies\System\EnableFirstLogonAnimation` = 0:** no "Hi,
  we're getting things ready" animation.
- **`HKLM\...\Uninstall\wexplorer`:** the same Settings > Apps entry that
  `wexplorer-setup.exe` writes, so uninstalling works the same way.
- **The Default user profile,** so every new account:
  `Software\Classes\{Folder,Directory,Drive}\shell\open`. Folders that any
  app opens appear in wexplorer's file manager.

Every registry value is read back before the image's hives are unloaded.
A value that did not stick stops the script, rather than surfacing at
first boot.

Nothing else in Windows is changed, removed or disabled. Windows Update
and feature updates keep working. A feature update can reset the Winlogon
`Shell` value. If it does, run `wexplorer-setup.exe` again (it is in
`C:\Program Files\wexplorer`).

### Writing the ISO

The ISO boots on UEFI and on legacy BIOS, as the source did.

- **With the ADK:** if the Windows ADK's Deployment Tools are installed,
  `oscdimg` writes the ISO the way Microsoft writes its own.
- **Without the ADK:** the script uses IMAPI2, which is built into
  Windows. It writes a UDF-only image, as `oscdimg -u2` does for
  Microsoft's media, so `install.wim` goes on whole at any size. IMAPI2's
  ISO 9660 and Joliet file systems refuse any file over about 2 GB.

### Answer files

`deploy\autounattend.xml` is an example. It answers the language and
licence questions and hides the online-account and privacy screens. Setup
then asks only for the disk and your local account. Its comments show how
to choose an edition and how to create the account ahead of time.
`ci\vm\autounattend.xml` is fully unattended. It wipes disk 0, so use it
only as a model.

## What wexplorer does at sign-in in place of explorer

Explorer does more at sign-in than draw the taskbar. wexplorer does the
same steps, in the same order:

1. **Tells Winlogon the shell is up.** It sets the shell-ready events
   (`ShellDesktopSwitchEvent`, `msgina: ShellReadyEvent`) after its first
   frame. Without this, the Welcome screen would stay until its timeout.
2. **Active Setup.** Each component under
   `HKLM\Software\Microsoft\Active Setup\Installed Components` that this
   user has not run, or ran at an older `Version`, runs its `StubPath`.
   The 32-bit components run as well. They run one at a time, in key-name
   order, and each is recorded in the user's hive. A new account would
   otherwise miss what installed software sets up per user. Turn it off
   with `active_setup = false` under `[shell]`.
3. **Startup apps.** HKLM RunOnce (for administrators), HKLM Run (64-bit
   and 32-bit), HKCU Run, the Startup folders, then HKCU RunOnce. Entries
   switched off in Settings are skipped.
4. **Store apps.** On Windows 11 24H2 and later, it starts Windows' own
   Store-app host (`ShellAppRuntime.exe`), so Settings, the Store and
   Store apps open without explorer.exe.

## Tested

CI runs these on every push, on a Windows Server 2025 runner (build 26100,
the Windows 11 24H2 code base):

- **The patcher end to end**, on Windows-like ISOs it generates. They have
  real boot files, a WIM with two editions captured from a fake Windows
  tree, and real registry hives:
  - `install.wim` with an edition picked by name and the rest left out;
  - the result patched again;
  - `install.esd` with an edition picked by index, from a source that
    boots without the key prompt (the new ISO must too);
  - split `install.swm` parts, run under Windows PowerShell 5.1.

  Each new ISO is mounted. CI checks its editions, the boot images in its
  catalog, and inside each edition the files and registry values.
- **A 5.6 GB ISO from IMAPI2** holding one 5.6 GB file, as `install.wim` is on current media.
- **`wexplorer-setup.exe`:**
  - install for everyone;
  - update while wexplorer runs from the install folder;
  - uninstall through the installed copy, as Settings > Apps runs it;
  - install and uninstall for one account.

  After each step, CI checks every file and registry value, including the
  Default user hive.

The *ISO in a VM* workflow (`.github/workflows/iso-vm.yml`, started by
hand) patches the real Windows 11 Enterprise evaluation ISO (build
26100.1742) and installs it unattended in QEMU/KVM. It then checks the
first sign-in: the shell, Active Setup, Start, a folder, Settings, and an
app on the taskbar. On the runner, without the ADK, patching that ISO
takes 7.4 minutes:
- 1 minute copying;
- 2.5 minutes mounting and adding wexplorer;
- 3.3 minutes for DISM to save the edition;
- 33 seconds for IMAPI2 to write the 5.04 GB ISO.
