# M9 manual test plan

These checks cover installing wexplorer for good: on a running PC with
`wexplorer-setup.exe`, and from a Windows ISO patched with
`deploy\wexplorer-iso.cmd` / `Build-WexplorerIso.ps1`. CI automates the
starred (★) items on generated media and on the runner itself (see
DEPLOYMENT.md, *Tested*). The M1 to M8 plans still apply.

## wexplorer-setup.exe on a running Windows
- [ ] Double-clicked: the dialog shows what is installed, with *Install for everyone* (shield icon), *Install for me only* and, once installed, *Uninstall*. Windows does not ask for administrator rights before it opens.
- [ ] ★ *Install for everyone* asks for administrator rights once. After *Sign out now* and signing back in, wexplorer is the shell. Another account gets it at its next sign-in, and a new account does too, with folders opening in wexplorer.
- [ ] Declining the administrator prompt changes nothing and says so.
- [ ] ★ *Install for me only* needs no administrator rights. Only this account gets wexplorer.
- [ ] ★ Run a newer setup while wexplorer is the shell: it finishes, and the new version is running after the next sign-in (`C:\Program Files\wexplorer\VERSION.txt`).
- [ ] ★ Settings > Apps lists wexplorer with its version. *Uninstall* there gives the shell back to explorer.exe at the next sign-in, and the folder is gone after a restart.
- [ ] ★ `wexplorer-setup --status` reports what is installed. `--install --quiet` and `--uninstall --quiet` show no dialog, and their exit codes are 0.
- [ ] A changed `C:\ProgramData\wexplorer\config.toml` is kept on uninstall; an unchanged one is removed.

## Patching an ISO
- [ ] Double-click `wexplorer-iso.cmd`: it asks for administrator rights, then for the ISO, the editions and the answer file. It writes `<name>-wexplorer.iso` next to the source ISO.
- [ ] Drop an ISO on `wexplorer-iso.cmd`: the same, without the file dialog.
- [ ] ★ A consumer ISO with several editions: `-Edition '*Pro' -OnlySelected` keeps only Pro, and the ISO is smaller.
- [ ] ★ A Media Creation Tool ISO or USB stick (`install.esd`): it is converted to install.wim and patched.
- [ ] ★ Split `install.swm` media are joined and patched.
- [ ] ★ An ISO patched before is patched again with a newer wexplorer.
- [ ] With the Windows ADK's Deployment Tools installed it uses oscdimg. ★ Without them it uses IMAPI2 (UDF, ★ a 5.6 GB ISO with a 5.6 GB file is written).
- [ ] ★ The new ISO's boot entries are the source's (for example the 2023-signed `efisys_EX.bin` on recent media). `-NoPrompt` boots without "Press any key".
- [ ] ★ Windows PowerShell 5.1 (a stock Windows) runs it, as does PowerShell 7.
- [ ] An ARM64 ISO: the ARM64 editions get `-ExeArm64`, or the x64 build with a warning.
- [ ] A run stopped half-way (Ctrl+C) leaves no DISM mount behind after the next run (`Get-WindowsImage -Mounted`).
- [ ] Not elevated: it stops at once with a clear message. Not enough space: it says how much it needs, and where.

## Installing from a patched ISO
- [ ] The ISO boots on UEFI (Secure Boot on) and on legacy BIOS: written to USB with Rufus, and in Hyper-V (generation 1 and 2), VirtualBox or VMware.
- [ ] With `deploy\autounattend.xml`, Setup asks only for the disk and the account, and no online-account screens appear.
- [ ] The first sign-in comes up in wexplorer. There is no long Welcome screen and no "Hi" animation, and explorer.exe never starts.
- [ ] Start opens with the Windows key. Settings opens. Apps show on the taskbar. Store apps open (24H2).
- [ ] Opening a folder from any app (a browser's "Show in folder", `start C:\`) opens wexplorer's file manager.
- [ ] The new account got `%APPDATA%\wexplorer\config.toml`, copied from `C:\ProgramData\wexplorer\config.toml`. With `-Config my.toml`, every new account starts with that config.
- [ ] Settings > Apps lists wexplorer, and uninstalling it works as above.

## Sign-in plumbing (any install)
- [ ] ★ Active Setup: install something that registers a component (for example Microsoft Edge, or Office), then sign in with a new account. Its per-user setup ran: the component is under `HKCU\Software\Microsoft\Active Setup\Installed Components`, and the log says `active setup: N components ran`.
- [ ] `active_setup = false` under `[shell]` skips it.
- [ ] The log says `shell ready signalled` with at least one event at each sign-in, and the Welcome screen does not wait.
- [ ] Startup apps still start after Active Setup, as before.

## Going back
- [ ] If wexplorer keeps crashing (three times in a minute), its supervisor starts explorer.exe.
- [ ] `wexplorer --unregister-folders` gives folders back to explorer for that user.
