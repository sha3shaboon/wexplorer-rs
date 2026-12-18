# Deploying wexplorer

There are three ways to make wexplorer the shell, from lightest to most
complete:

| Way | For | Undo |
|---|---|---|
| `scripts\try-now.ps1` | Trying it in your current session. Nothing is changed for good. | Sign out, or *Switch to Windows Explorer* in the taskbar menu |
| `scripts\install-shell.ps1 [-Scope Machine]` | An existing PC: you (or every user) get wexplorer at the next sign-in | `scripts\uninstall-shell.ps1 [-Scope Machine]` |
| `deploy\Build-WexplorerIso.ps1` | New installs: a Windows ISO that starts with wexplorer from the first sign-in | `uninstall-shell.ps1 -Scope Machine` (it is in `C:\Program Files\wexplorer`) |

explorer.exe is never removed. If the shell crashes three times within a
minute, wexplorer's supervisor starts explorer.exe instead, and Ctrl+Shift+Esc
(Task Manager, *Run new task*, `explorer.exe`) always gets you the old shell.

## A Windows ISO with wexplorer

You need Windows 10 or 11, an elevated PowerShell, and about three times
the ISO's size free on the work drive.

1. Download a Windows 11 ISO from microsoft.com/software-download/windows11
   (or the Enterprise evaluation from the Evaluation Center).
2. Get wexplorer: the release zip, which has `wexplorer.exe`, `deploy\` and
   `config\`, or a build of this repository.
3. Run, from the folder that holds `wexplorer.exe`:

   ```powershell
   .\deploy\Build-WexplorerIso.ps1 -SourceIso Win11_24H2_English_x64.iso `
       -OutIso Win11-wexplorer.iso -Exe .\wexplorer.exe -Unattend .\deploy\autounattend.xml
   ```

   This takes 10 to 30 minutes, mostly DISM saving each edition. Keep only
   the edition you want with `-Index 6 -OnlyIndex` (see
   `Get-WindowsImage -ImagePath E:\sources\install.wim`). This saves both
   time and space.
4. Write the ISO to a USB stick with Rufus, or boot it in a VM. Install
   Windows as usual. The first sign-in comes up in wexplorer.

### What the script changes

In each edition of `install.wim`, through `deploy\Add-Wexplorer.ps1`:

- `C:\Program Files\wexplorer\`: `wexplorer.exe` and `uninstall-shell.ps1`.
- `C:\ProgramData\wexplorer\config.toml`: every new user's starting config.
  Pass `-Config my.toml` to give everyone your own taskbar, pins and theme.
  Each user then gets their own copy in `%APPDATA%\wexplorer\`.
- `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell` =
  `"C:\Program Files\wexplorer\wexplorer.exe"`: the shell for every user.
- `HKLM\...\Policies\System\EnableFirstLogonAnimation` = 0: no "Hi, we're
  getting things ready" animation at the first sign-in. Use
  `-KeepFirstLogonAnimation` to keep it.
- In the Default user profile (so in every new account),
  `Software\Classes\{Folder,Directory,Drive}\shell\open`: folders that any
  app opens appear in wexplorer's file manager. A user can undo it with
  `wexplorer --unregister-folders`. Use `-NoFolderHandler` to leave it out.

Nothing else in Windows is changed, removed or disabled. Windows Update
and feature updates keep working. A feature update can reset the Winlogon
`Shell` value. If it does, run `install-shell.ps1 -Scope Machine` again.

### Writing the ISO

The ISO boots on UEFI and on legacy BIOS. With the Windows ADK's
Deployment Tools installed, `oscdimg` writes it as Microsoft's own ISOs
are written. Without the ADK, the script uses IMAPI2, which is built into
Windows. Because IMAPI2's file systems cannot hold a file of 4 GB or more,
the script first splits `install.wim` into `install.swm` parts, which
Windows Setup reads as one image. Choose the tool with `-IsoTool oscdimg`
or `-IsoTool imapi`.

### Answer files

`deploy\autounattend.xml` is an example. It answers the language and
licence questions and hides the online-account and privacy screens. Setup
then asks only for the disk and your local account. Its comments show how
to choose an edition and how to create the account ahead of time.
`ci\vm\autounattend.xml` is a fully unattended one, used by the CI VM. It
wipes disk 0, so use it only as a model.

### Other images and offline Windows

`deploy\Add-Wexplorer.ps1 -WindowsRoot <dir>` works on any offline Windows
tree:

- a mounted WIM (`Mount-WindowsImage`);
- a VHD(X);
- a Windows installation on another disk;
- a MDT or ConfigMgr task sequence step (run it in WinPE against the
  applied image).

To add your own files to the image, pass
`-AddFiles @{ 'C:\src\file' = 'path\in\image' }`.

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

The *ISO in a VM* workflow (`.github/workflows/iso-vm.yml`) runs on every
change to these tools:

1. It downloads the Windows 11 Enterprise evaluation ISO.
2. It builds an ISO with `Build-WexplorerIso.ps1`, using IMAPI2 as on a PC
   without the ADK.
3. It installs that ISO unattended in a QEMU/KVM VM (UEFI, no network).
4. It checks the first sign-in:
   - wexplorer is the shell, and explorer.exe never starts;
   - Active Setup ran, and the user got the machine config;
   - Start opens with the Windows key, a folder opens in wexplorer,
     Settings opens, and Notepad shows on the taskbar.

   It takes screenshots of each step.
