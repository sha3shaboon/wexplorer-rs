# Architecture

## Processes

```
winlogon ──starts──▶ wexplorer.exe            (supervisor, tiny, no UI)
                        │  restarts on crash, falls back to explorer.exe
                        └─▶ wexplorer.exe --shell   (the shell: all UI, one thread)
                               └─ worker threads: launches, config watcher
```

- The **supervisor** applies `wex_core::watchdog::CrashPolicy`. A clean exit
  stops it. A crash restarts the shell. More than `watchdog_max_restarts`
  crashes inside `watchdog_window_secs` start `explorer.exe`, and the
  supervisor then waits for it so Winlogon's `AutoRestartShell` does not
  start a second shell. Special exit codes ask for a restart or for explorer.
- The **shell** runs all UI on one thread with a standard Win32 message loop.
  Anything that can block (launching programs through `ShellExecuteExW`,
  watching the config folder) runs on a worker thread and reports back with
  `PostMessage`.

Later milestones add out-of-process helpers where isolation pays off, such
as the shell-extension host for third-party context menus (M4).

## Rendering

Each shell window is a `WS_EX_NOREDIRECTIONBITMAP` popup whose content is a
DXGI flip-model swapchain hosted in a DirectComposition visual. Drawing uses
a Direct2D device context, and text uses DirectWrite.

- One D3D11 device per UI thread, shared by every window. It falls back to
  WARP when there is no GPU, which is the case on CI VMs.
- Premultiplied alpha: windows can be translucent and rounded without
  layered-window tricks, and acrylic/blur/Mica backdrops show through.
- Everything is laid out in DIPs and each surface carries its monitor's DPI,
  so it is crisp at any scale.
- **Nothing renders unless something changed.** Windows are repainted on
  `WM_PAINT` after an explicit invalidate. No animation loop runs, and the
  clock timer fires once a minute. The self-test measures idle CPU, and CI
  fails at 1% or more.
- A lost GPU device makes the shell exit with `EXIT_RESTART`. The supervisor
  starts a fresh process, which is the most reliable way to rebuild every
  device object.

## State and reentrancy

All shell state lives in one `Shell` value in a thread-local. Every window
procedure borrows it for the length of one message.

Some Win32 calls made while handling a message send another message to one
of our windows synchronously (`SetWindowPos`, `DestroyWindow`,
`SetForegroundWindow`...). That nested message cannot borrow the state
again, so it gets `DefWindowProc`. This is safe because handlers never
depend on nested messages: sizes, positions and repaints are always driven
explicitly. The rare call that pumps messages (the modal move loop when
dragging the run box) is queued with `window::defer` and runs after the
borrow is released.

## Window tracking

Out-of-context `SetWinEventHook` hooks watch create/destroy/show/hide, name
changes, minimize, cloak and foreground changes. The callbacks only
`PostMessage` to the controller window. The controller re-evaluates that one
window with the same rules the Windows taskbar uses
(`wex_core::taskbar::wants_button`) and updates `TaskbarModel`. Shell hook
messages add flashing (`HSHELL_FLASH`) and minimize-animation targets
(`HSHELL_GETMINRECT`). There is no polling.

Window titles come from `GetWindowTextW`, which reads the cached caption of
other processes' windows without sending messages. Icons come from
`WM_GETICON` with `SMTO_ABORTIFHUNG` and a 100 ms cap. A hung app cannot
freeze the shell.

## Shell registration (shell mode)

- `SetShellWindow` and `SetProgmanWindow` point at our `Progman` desktop
  window, and `SetTaskmanWindow` at the controller. That gives us shell hook
  messages and `SC_TASKLIST` (Ctrl+Esc).
- `SPI_SETMINIMIZEDMETRICS` with `ARW_HIDE` keeps minimized windows from
  being parked as title bars at the bottom-left.
- `SPI_SETWORKAREA` reserves the taskbar's space, so maximized windows don't
  cover it.
- The taskbar's class is `Shell_TrayWnd`, which apps look for. The tray
  protocol arrives there in M2.

In **dev mode** (explorer running) none of that happens. The taskbar
registers as an AppBar, so explorer reserves space for it.

## Testing

- `wex-core` has unit tests for every model, layout and policy decision.
- `--selftest DIR` drives the real shell through the same code paths as
  user input: it launches windows, clicks their buttons, opens menus, types
  in the run box and edits the config file. It verifies each effect with
  Win32 queries, saves screenshots and writes `report.json`.
- CI runs it on a Windows VM twice: next to explorer (dev mode) and with
  explorer killed (shell mode). It also kills the shell repeatedly to prove
  that the supervisor restarts it and then falls back to explorer.
