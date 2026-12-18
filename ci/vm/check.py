"""CI only: decide whether the VM's first sign-in went as it should."""
import json
import sys

path = sys.argv[1]
try:
    with open(path, encoding="utf-8-sig") as f:
        s = json.load(f)
except (OSError, ValueError) as e:
    print(f"FAIL no summary from the VM ({e})")
    sys.exit(1)

checks = [
    ("wexplorer is the machine's shell", "wexplorer" in str(s.get("machine_shell", "")).lower()),
    ("wexplorer is running", (s.get("wexplorer_processes") or 0) >= 1),
    ("explorer.exe never started", not s.get("explorer_running") and not s.get("explorer_running_at_end")),
    ("first frame logged", bool(s.get("first_frame_line"))),
    ("Active Setup ran for the new user", (s.get("active_setup_user_records") or 0) > 0 and bool(s.get("active_setup_line"))),
    ("new user got the machine config", bool(s.get("machine_config")) and bool(s.get("user_config"))),
    ("folders open in wexplorer", "wexplorer" in str(s.get("folder_handler", "")).lower() and bool(s.get("folder_window"))),
    ("Settings opens without explorer.exe", bool(s.get("settings_opened"))),
    ("no collector error", not s.get("error")),
]
failed = 0
for name, ok in checks:
    print(f"{'PASS' if ok else 'FAIL'} {name}")
    failed += not ok
print(f"shell ready: {s.get('shell_ready_line')}")
print(f"{len(checks) - failed}/{len(checks)} passed")
sys.exit(1 if failed else 0)
