# M9 manual test plan

These checks cover installing wexplorer for good: on an existing PC, and
from a Windows ISO built with `deploy\Build-WexplorerIso.ps1`. The *ISO in
a VM* workflow automates the starred (★) items: it uses the Windows 11
Enterprise evaluation ISO, IMAPI2 and a VM with no network. The M1 to M8
plans still apply.

## Building the ISO
- [ ] ★ `Build-WexplorerIso.ps1 -SourceIso <Windows 11 ISO> -OutIso out.iso` finishes from an elevated PowerShell, and prints the time of each step.
- [ ] With the Windows ADK's Deployment Tools installed, it uses oscdimg. ★ Without them, it uses IMAPI2 and splits install.wim.
- [ ] A consumer ISO with several editions: every edition is changed. With `-Index 6 -OnlyIndex` (Pro), only that edition is kept, and the ISO is smaller.
- [ ] A Media Creation Tool ISO with `install.esd`: the editions are exported to install.wim first.
- [ ] A run that was stopped half-way (Ctrl+C) leaves no DISM mount behind after the next run (`Get-WindowsImage -Mounted`).
- [ ] Not elevated: it stops at once with a clear message.

## Installing from it
- [ ] The ISO boots on UEFI (Secure Boot on) and on legacy BIOS: written to USB with Rufus, and in Hyper-V (generation 1 and 2), VirtualBox or VMware.
- [ ] ★ With `deploy\autounattend.xml`, Setup asks only for the disk and the account, and no online-account screens appear.
- [ ] ★ The first sign-in comes up in wexplorer. There is no long Welcome screen and no "Hi" animation, and explorer.exe never starts.
- [ ] ★ Start opens with the Windows key. ★ Settings opens. ★ Apps show on the taskbar. Store apps open (24H2).
- [ ] ★ Opening a folder from any app (a browser's "Show in folder", `start C:\`) opens wexplorer's file manager.
- [ ] ★ The new account got `%APPDATA%\wexplorer\config.toml`, copied from `C:\ProgramData\wexplorer\config.toml`.
- [ ] With `-Config my.toml`, every new account starts with that config.
- [ ] A second account made later gets the same: wexplorer, the config and the folder handler.

## Sign-in plumbing (any install)
- [ ] ★ Active Setup: install something that registers a component (for example Microsoft Edge, or Office), then sign in with a new account. Its per-user setup ran: the component is under `HKCU\Software\Microsoft\Active Setup\Installed Components`, and the log says `active setup: N components ran`.
- [ ] `active_setup = false` under `[shell]` skips it.
- [ ] The log says `shell ready signalled` with at least one event at each sign-in, and the Welcome screen does not wait.
- [ ] Startup apps still start after Active Setup, as before.

## Going back
- [ ] `C:\Program Files\wexplorer\uninstall-shell.ps1 -Scope Machine` (elevated), then sign out and back in: explorer.exe is the shell again.
- [ ] `wexplorer --unregister-folders` gives folders back to explorer for that user.
- [ ] If wexplorer keeps crashing (three times in a minute), its supervisor starts explorer.exe.
