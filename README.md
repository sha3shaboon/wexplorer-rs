# wexplorer

A fast, native replacement for the Windows shell (`explorer.exe`), written in Rust.

Every shell surface (taskbar, desktop, menus, run box, and later the tray,
Start, file manager, Alt-Tab, quick settings) is drawn by our own renderer
on Direct2D, DirectWrite and DirectComposition. There's no web view, no
XAML and no UI framework. The goal is a shell that starts instantly, answers
on the next frame, and uses no CPU while you're not touching it.

**Status: milestone 1 of 9 done** (shell foundation). See [docs/ROADMAP.md](docs/ROADMAP.md).

![wexplorer as the real shell on a CI VM: taskbar, launcher menu, wallpaper](docs/img/m1-shell-mode.png)

*Real shell mode on a fresh Windows VM with explorer.exe killed, from the CI self-test.
First frame 39 ms after start, 0% idle CPU.*

## What works today (M1)

- **Real shell replacement.** Registers as the shell (`SetShellWindow`,
  `SetTaskmanWindow`, a `Progman` desktop, work area, hidden minimized
  windows). A supervisor process restarts the shell if it crashes and falls
  back to `explorer.exe` after repeated crashes.
- **Desktop.** Your Windows wallpaper (or one from the config) on every
  monitor, in fill/fit/stretch/center/tile/span modes.
- **Taskbar.** Launcher button, pinned apps, a live button for each window
  with icon, title, active, flashing and minimized states, click to
  activate/minimize/restore, middle-click to close, a right-click window
  menu, overflow, and a clock that updates once a minute (no timers ticking
  in between).
- **Menus** for the launcher, windows, taskbar and desktop, with keyboard
  navigation and mnemonics.
- **Run box** (Win+R): history, inline completion, Ctrl+Shift+Enter to run
  as administrator, paths with spaces work without quotes.
- **Hotkeys** (when explorer isn't running): Win+R run, Win+E files,
  Win+D show desktop, Win+S or Ctrl+Esc launcher.
- **Session:** sign out, restart and shut down from the launcher.
- **Live config:** `%APPDATA%\wexplorer\config.toml` reloads the moment you
  save it. See [config/default.toml](config/default.toml) for every option.
- Per-monitor DPI, plus acrylic, blur or Mica backdrops.

## Try it

Get `wexplorer.exe` from the latest CI run's `wexplorer-windows-x64`
artifact, or build it yourself (below). Then pick one:

| How | What happens | How to go back |
|---|---|---|
| `scripts\try-now.ps1` | Asks explorer.exe to exit and starts wexplorer in this session. Changes no settings. | Launcher → *Switch to Windows Explorer*, or sign out |
| `scripts\install-shell.ps1` | Sets wexplorer as your shell (per user, `-Scope Machine` for everyone). Takes effect at next sign-in. | `scripts\uninstall-shell.ps1`, then sign out |
| `wexplorer.exe --dev` | Runs next to explorer, docked as an app bar. Good for poking around. | Launcher → *Exit wexplorer* |

**If you get stuck:** Ctrl+Shift+Esc opens Task Manager → *Run new task* →
`explorer.exe`. Signing out always works too.

Testing in a VM is recommended. The self-test in CI runs exactly this
scenario on a fresh Windows VM on every push.

## Build

```powershell
# On Windows (MSVC toolchain)
cargo build --release          # target\release\wexplorer.exe
cargo test --workspace

# End-to-end self-test on your own machine/VM (writes screenshots + report.json)
target\release\wexplorer.exe --dev --selftest .\selftest-out
```

From Linux or macOS you can run the core tests and cross-check the Windows code:

```sh
cargo test --workspace
rustup target add x86_64-pc-windows-gnu
cargo clippy --workspace --target x86_64-pc-windows-gnu
# with mingw-w64 installed you can also link a real .exe:
cargo build --release --target x86_64-pc-windows-gnu
```

## Layout

| Crate | What it does |
|---|---|
| `crates/wex-core` | Platform-independent logic: config, taskbar model and layout, menus, text editing, history, watchdog policy. Unit-tested on any OS. |
| `crates/wex-win` | Native Windows layer: the D3D11/D2D/DirectWrite/DirectComposition renderer, windows and DPI, menu and text box widgets, icons, backdrops, clipboard, capture. |
| `crates/wexplorer` | The shell executable: supervisor, shell registration, window tracking, taskbar, desktop, menus, run box, self-test. |

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how it fits together and
[docs/M1-TEST-PLAN.md](docs/M1-TEST-PLAN.md) for the manual test checklist.

## License

MIT OR Apache-2.0
