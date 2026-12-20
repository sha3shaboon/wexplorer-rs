//! `--selftest DIR`: open the window, drive every page through the same
//! code the mouse and keyboard use, check the numbers and the actions
//! (ending a process and a tree, priority, settings, Run new task), take a
//! screenshot of each page in light and dark, and write `report.json`. The
//! exit code is 0 only if every check passed.

use std::path::Path;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::*;

use wex_core::taskmgr::{Device, Page, Speed};

use crate::app::{with, App, Cmd, DialogHit, DialogKind, Hit, View};
use crate::tables::Item;

struct Check {
    name: String,
    ok: bool,
    detail: String,
}

struct Run {
    checks: Vec<Check>,
    shots: Vec<String>,
}

impl Run {
    fn check(&mut self, name: &str, ok: bool, detail: impl Into<String>) {
        let detail = detail.into();
        crate::log(&format!("check {name}: {} {detail}", if ok { "OK" } else { "FAILED" }));
        self.checks.push(Check { name: name.into(), ok, detail });
    }
}

/// Run the message loop for `ms`.
fn pump(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Pump until `f` holds (or `ms` pass).
fn wait(ms: u64, f: impl Fn(&mut App) -> bool) -> bool {
    let end = Instant::now() + Duration::from_millis(ms);
    loop {
        if with(|a| f(a)).unwrap_or(false) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        pump(20);
    }
}

fn a<R>(f: impl FnOnce(&mut App) -> R) -> R {
    with(f).expect("the app is there")
}

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn shot(run: &mut Run, hwnd: HWND, dir: &Path, name: &str) {
    a(|a| a.invalidate());
    pump(350);
    let file = format!("{name}.png");
    let path = dir.join(&file);
    let r = wex_win::window::window_rect(hwnd);
    let gfx = a(|a| a.gfx.clone());
    match wex_win::capture::capture_png(&gfx, r, &path.to_string_lossy()) {
        Ok(()) => run.shots.push(file),
        Err(e) => crate::log(&format!("screenshot {name} failed: {e}")),
    }
}

fn find_proc(a: &App, pid: u32) -> Option<u64> {
    a.tick.as_ref()?.sample.procs.iter().find(|p| p.pid == pid).map(|p| p.created)
}

fn children_of(a: &App, pid: u32) -> Vec<u32> {
    a.tick.as_ref().map(|t| t.sample.procs.iter().filter(|p| p.ppid == pid).map(|p| p.pid).collect()).unwrap_or_default()
}

pub fn run(hwnd: HWND, dir: &Path) -> bool {
    let mut run = Run { checks: Vec::new(), shots: Vec::new() };
    let started = Instant::now();
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    pump(300);
    run.check("window", a(|a| a.frame.w > 0.0 && !a.frame.nav.is_empty()), format!("{:?}", a(|a| (a.frame.w, a.frame.h))));

    // The first numbers.
    let ticked = wait(5000, |a| a.tick.is_some() && a.stats.ticks >= 2);
    let (procs, groups, rows, cost) = a(|a| {
        (
            a.tick.as_ref().map(|t| t.sample.procs.len()).unwrap_or(0),
            a.groups.len(),
            a.table.rows.len(),
            a.tick.as_ref().map(|t| t.cost_ms).unwrap_or(-1.0),
        )
    });
    run.check("sampler ticks", ticked, format!("{} ticks, last read took {cost:.1} ms", a(|a| a.stats.ticks)));
    run.check("processes read", procs > 20, format!("{procs} processes, {groups} groups"));
    run.check("processes page rows", rows > 5, format!("{rows} rows"));
    let me = std::process::id();
    let own = a(|a| a.tick.as_ref().and_then(|t| t.sample.procs.iter().find(|p| p.pid == me).cloned()));
    run.check(
        "own process found",
        own.as_ref().is_some_and(|p| p.name.eq_ignore_ascii_case("wex-taskmgr.exe") && p.private_ws > 0),
        format!("{own:?}"),
    );
    let sections: Vec<String> = a(|a| {
        a.table.rows.iter().filter_map(|r| if let Item::Section(s) = &r.item { Some(s.title().to_string()) } else { None }).collect()
    });
    run.check("processes grouped by type", sections.len() >= 2, sections.join(", "));
    let info = a(|a| a.tick.as_ref().and_then(|t| t.info.get(&(me, own.as_ref().map(|p| p.created).unwrap_or(0))).cloned()));
    run.check(
        "process details read",
        info.as_ref().is_some_and(|i| i.path.to_ascii_lowercase().ends_with("wex-taskmgr.exe") && !i.user.is_empty()),
        format!("{info:?}"),
    );
    shot(&mut run, hwnd, dir, "processes-light");

    // Sorting: CPU, busiest first.
    a(|a| a.activate(Hit::Header(2)));
    let sorted = a(|a| {
        let s = a.sort_of(Page::Processes);
        (s, a.table.cols.get(2).map(|c| c.title).unwrap_or(""))
    });
    run.check("sort by a column", sorted.0 == (2, true), format!("{:?} on {}", sorted.0, sorted.1));
    a(|a| a.activate(Hit::Header(0)));

    // Search.
    a(|a| {
        a.search.edit.set_text("wex-taskmgr");
        a.rebuild();
    });
    let found = a(|a| a.table.rows.iter().filter(|r| !matches!(r.item, Item::Section(_))).count());
    let all_match = a(|a| a.table.rows.iter().any(|r| matches!(r.item, Item::Group { pid, .. } | Item::Proc { pid, .. } if pid == me)));
    run.check("search filters", found >= 1 && found < rows && all_match, format!("{found} rows for \"wex-taskmgr\""));
    a(|a| {
        a.search.edit.set_text("");
        a.rebuild();
    });

    // Details: every process, ours with its user and architecture.
    a(|a| a.go(View::Page(Page::Details)));
    pump(100);
    let details = a(|a| a.table.rows.len());
    let mine = a(|a| {
        a.table
            .rows
            .iter()
            .find(|r| matches!(r.item, Item::Proc { pid, .. } if pid == me))
            .map(|r| r.cells.iter().map(|c| c.text.clone()).collect::<Vec<_>>().join(" | "))
    });
    run.check(
        "details page",
        details >= procs.saturating_sub(5) && mine.is_some(),
        format!("{details} rows; ours: {}", mine.unwrap_or_default()),
    );
    shot(&mut run, hwnd, dir, "details-light");

    // Run new task: a stand-in process through the dialog.
    a(|a| a.run_dialog());
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    a(|a| {
        if let Some(f) = a.dialog.as_mut().and_then(|d| d.field.as_mut()) {
            f.edit.set_text(&format!("\"{exe}\" --sleep 120"));
        }
    });
    shot(&mut run, hwnd, dir, "run-dialog-light");
    a(|a| a.dialog_press(DialogHit::Button(1)));
    let closed = a(|a| a.dialog.is_none());
    let sleeper = || -> Option<u32> {
        with(|a| {
            a.tick
                .as_ref()
                .and_then(|t| t.sample.procs.iter().find(|p| p.pid != me && p.name.eq_ignore_ascii_case("wex-taskmgr.exe")).map(|p| p.pid))
        })
        .flatten()
    };
    let appeared = wait(6000, |a| {
        a.sampler.now();
        a.tick.as_ref().is_some_and(|t| t.sample.procs.iter().any(|p| p.pid != me && p.name.eq_ignore_ascii_case("wex-taskmgr.exe")))
    });
    let pid = sleeper();
    run.check("run new task", closed && appeared, format!("dialog closed: {closed}, process: {pid:?}"));

    // Priority, then End task.
    if let Some(pid) = pid {
        let created = a(|a| find_proc(a, pid)).unwrap_or(0);
        let item = Item::Proc { pid, created };
        let below = windows::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS;
        a(|a| a.run_cmd(Cmd::SetPriority(below.0), item.clone()));
        let now = crate::sys::procs::priority_of(pid);
        run.check("set priority", now == Some(below), format!("{now:?}"));
        let aff = crate::sys::affinity(pid);
        run.check("read affinity", aff.is_some_and(|(m, s)| m != 0 && s != 0), format!("{aff:?}"));
        a(|a| a.run_cmd(Cmd::EndTask, item));
        let gone = wait(5000, |a| {
            a.sampler.now();
            find_proc(a, pid).is_none()
        });
        run.check("end task", gone, format!("pid {pid}"));
    } else {
        run.check("set priority", false, "no stand-in process");
        run.check("end task", false, "no stand-in process");
    }

    // End process tree: a stand-in that started another.
    let tree = std::process::Command::new(&exe).arg("--sleep-tree").spawn().ok().map(|c| c.id());
    let ready = tree.is_some_and(|root| {
        wait(6000, |a| {
            a.sampler.now();
            !children_of(a, root).is_empty()
        })
    });
    if let (Some(root), true) = (tree, ready) {
        let kids = a(|a| children_of(a, root));
        let created = a(|a| find_proc(a, root)).unwrap_or(0);
        a(|a| a.run_cmd(Cmd::EndTree, Item::Proc { pid: root, created }));
        let asked = a(|a| matches!(a.dialog.as_ref().map(|d| &d.kind), Some(DialogKind::Confirm(Cmd::EndTree, _))));
        shot(&mut run, hwnd, dir, "confirm-light");
        a(|a| a.dialog_ok());
        let gone = wait(5000, |a| {
            a.sampler.now();
            find_proc(a, root).is_none() && kids.iter().all(|k| find_proc(a, *k).is_none())
        });
        run.check("end process tree", asked && gone, format!("root {root}, children {kids:?}, confirmed: {asked}"));
    } else {
        run.check("end process tree", false, format!("tree didn't start: {tree:?}"));
    }

    // Performance.
    a(|a| a.go(View::Page(Page::Performance)));
    let hist = wait(4000, |a| a.history.cpu.len() >= 3);
    let (cpu, mem_total, devices, cores) = a(|a| {
        (
            a.tick.as_ref().map(|t| t.cpu).unwrap_or(-1.0),
            a.tick.as_ref().map(|t| t.mem.total).unwrap_or(0),
            a.devices(),
            a.history.cores.len(),
        )
    });
    run.check("cpu graph", hist && (0.0..=1.0).contains(&cpu), format!("{} samples, now {:.1}%", a(|a| a.history.cpu.len()), cpu * 100.0));
    run.check("memory read", mem_total > 1 << 30, format!("{} total", wex_core::taskmgr::fmt_size(mem_total)));
    run.check(
        "logical processors",
        cores >= 1 && cores == a(|a| a.cpu.logical),
        format!("{cores} graphs, cpu {}", a(|a| format!("{:?}", a.cpu))),
    );
    let disks = devices.iter().filter(|d| matches!(d, Device::Disk(_))).count();
    let nets = devices.iter().filter(|d| matches!(d, Device::Net(_))).count();
    let gpus = devices.iter().filter(|d| matches!(d, Device::Gpu(_))).count();
    run.check("devices listed", devices.len() >= 3 && disks >= 1, format!("{disks} disks, {nets} networks, {gpus} GPUs"));
    shot(&mut run, hwnd, dir, "performance-cpu-light");
    a(|a| a.activate(Hit::CpuMode(1)));
    shot(&mut run, hwnd, dir, "performance-cores-light");
    a(|a| a.activate(Hit::CpuMode(0)));
    for (i, d) in devices.iter().enumerate() {
        let name = match d {
            Device::Cpu => continue,
            Device::Memory => "memory".to_string(),
            Device::Disk(k) => format!("disk{k}"),
            Device::Net(k) => format!("net{k}"),
            Device::Gpu(k) => format!("gpu{k}"),
        };
        if matches!(d, Device::Disk(k) | Device::Net(k) | Device::Gpu(k) if *k > 0) {
            continue;
        }
        a(|a| a.activate(Hit::Device(i)));
        shot(&mut run, hwnd, dir, &format!("performance-{name}-light"));
    }
    a(|a| a.device = Device::Cpu);

    // Services.
    a(|a| a.go(View::Page(Page::Services)));
    let (services, running) =
        a(|a| a.tick.as_ref().map(|t| (t.services.len(), t.services.iter().filter(|s| s.running).count())).unwrap_or((0, 0)));
    run.check(
        "services page",
        services > 50 && running > 10 && a(|a| a.table.rows.len()) == services,
        format!("{services} services, {running} running"),
    );
    shot(&mut run, hwnd, dir, "services-light");

    // Startup apps.
    a(|a| a.go(View::Page(Page::Startup)));
    let startup = a(|a| (a.startup.len(), a.table.rows.len()));
    run.check("startup page", startup.0 == startup.1, format!("{} apps", startup.0));
    shot(&mut run, hwnd, dir, "startup-light");

    // Users.
    a(|a| a.go(View::Page(Page::Users)));
    let users = a(|a| (a.tick.as_ref().map(|t| t.sessions.len()).unwrap_or(0), a.table.rows.len()));
    run.check("users page", users.0 >= 1 && users.1 >= 1, format!("{} sessions, {} rows", users.0, users.1));
    shot(&mut run, hwnd, dir, "users-light");

    // Settings: a choice is saved in the config file.
    a(|a| a.go(View::Settings));
    a(|a| a.activate(Hit::Choice(0, 0)));
    let saved = std::fs::read_to_string(dir.join("config.toml")).unwrap_or_default();
    run.check(
        "settings saved",
        saved.contains("update_speed = \"high\"") && a(|a| a.speed) == Speed::High,
        saved.lines().filter(|l| l.contains("update_speed")).collect::<Vec<_>>().join(" "),
    );
    shot(&mut run, hwnd, dir, "settings-light");
    a(|a| a.activate(Hit::Choice(0, 1)));

    // The context menu.
    a(|a| a.go(View::Page(Page::Processes)));
    pump(100);
    let row = a(|a| a.table.rows.iter().position(|r| matches!(r.item, Item::Group { pid, .. } if pid == me)));
    if let Some(row) = row {
        a(|a| a.context_menu(row, wex_core::Point::new(a.frame.body.x + 160.0, a.frame.body.y + 80.0)));
        let items = a(|a| {
            a.menu
                .as_ref()
                .map(|m| m.items.iter().filter(|e| e.cmd.is_some()).map(|e| e.label.clone()).collect::<Vec<_>>())
                .unwrap_or_default()
        });
        run.check("context menu", items.iter().any(|l| l == "End task") && items.iter().any(|l| l == "Go to details"), items.join(", "));
        shot(&mut run, hwnd, dir, "menu-light");
        a(|a| a.menu = None);
    } else {
        run.check("context menu", false, "own row not found");
    }

    // UI Automation.
    let tree = crate::access::tree(hwnd);
    let problems = tree.as_ref().map(|t| t.problems()).unwrap_or_default();
    let names: Vec<String> = tree
        .as_ref()
        .map(|t| t.nodes.iter().filter(|n| n.role == wex_core::a11y::Role::TabItem).map(|n| n.name.clone()).collect())
        .unwrap_or_default();
    let datarows = tree.as_ref().map(|t| t.nodes.iter().filter(|n| n.role == wex_core::a11y::Role::DataItem).count()).unwrap_or(0);
    run.check(
        "ui automation tree",
        names.len() == 7 && datarows > 3 && problems.is_empty(),
        format!("pages {names:?}, {datarows} rows, problems {problems:?}"),
    );

    // Dark.
    let _ = std::fs::write(dir.join("config.toml"), "[theme]\nmode = \"dark\"\n");
    a(|a| a.theme_changed());
    run.check("dark theme", a(|a| a.theme.tokens.dark), "");
    for (page, name) in [
        (Page::Processes, "processes"),
        (Page::Performance, "performance-cpu"),
        (Page::Details, "details"),
        (Page::Services, "services"),
        (Page::Startup, "startup"),
        (Page::Users, "users"),
    ] {
        a(|a| a.go(View::Page(page)));
        shot(&mut run, hwnd, dir, &format!("{name}-dark"));
    }
    a(|a| a.go(View::Settings));
    shot(&mut run, hwnd, dir, "settings-dark");
    a(|a| a.go(View::Page(Page::Processes)));
    a(|a| a.error("Only an administrator can change this.", true));
    let snack = a(|a| a.snack.as_ref().map(|s| s.elevate));
    shot(&mut run, hwnd, dir, "snackbar-dark");
    run.check(
        "snackbar offers administrator",
        snack == Some(!crate::sys::is_elevated()),
        format!("{snack:?}, elevated: {}", crate::sys::is_elevated()),
    );
    a(|a| a.snack = None);

    // Speed.
    let paint_ms = a(|a| a.stats.last_paint_ms);
    run.check("paints quickly", paint_ms < 60.0, format!("last paint {paint_ms:.1} ms, {} paints", a(|a| a.stats.paints)));

    let passed = run.checks.iter().all(|c| c.ok);
    let checks: Vec<String> = run
        .checks
        .iter()
        .map(|c| format!("    {{\"name\": {}, \"ok\": {}, \"detail\": {}}}", json_str(&c.name), c.ok, json_str(&c.detail)))
        .collect();
    let report = format!(
        "{{\n  \"passed\": {passed},\n  \"elevated\": {},\n  \"seconds\": {:.1},\n  \"checks\": [\n{}\n  ],\n  \"screenshots\": [{}]\n}}\n",
        crate::sys::is_elevated(),
        started.elapsed().as_secs_f64(),
        checks.join(",\n"),
        run.shots.iter().map(|s| json_str(s)).collect::<Vec<_>>().join(", ")
    );
    let _ = std::fs::write(dir.join("report.json"), report);
    let ok = run.checks.iter().filter(|c| c.ok).count();
    crate::log(&format!("self-test: {ok}/{} checks passed", run.checks.len()));
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    pump(100);
    passed
}

/// `--soak MINUTES`: goes round the pages (and Settings) until the time is
/// up, for the shell's soak test to watch for leaks.
pub fn soak(minutes: f64) {
    let end = Instant::now() + Duration::from_secs_f64(minutes * 60.0);
    crate::log(&format!("soak: {minutes} minutes"));
    let mut rounds = 0u32;
    while Instant::now() < end {
        for p in Page::ALL {
            a(|a| a.go(View::Page(p)));
            pump(1500);
            if Instant::now() >= end {
                break;
            }
        }
        a(|a| a.go(View::Settings));
        pump(800);
        rounds += 1;
    }
    a(|a| a.go(View::Page(Page::Processes)));
    crate::log(&format!("soak: done after {rounds} rounds"));
}
