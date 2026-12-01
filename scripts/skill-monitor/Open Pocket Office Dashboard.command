#!/bin/sh
set -eu
export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"
cd "$(dirname "$0")" || exit 1
office_dir="$(cd ../.. && pwd)"
binary=pixtuoid
if [ ! -f "$office_dir/crates/$binary/Cargo.toml" ]; then
  binary=pocket-office
fi
office_bin="$office_dir/target/debug/$binary"
panel_dir="$office_dir/crates/$binary/src/tui"
if [ ! -x "$office_bin" ] || [ "$panel_dir/skill_monitor.rs" -nt "$office_bin" ] || [ "$panel_dir/mod.rs" -nt "$office_bin" ]; then
  cargo build --locked --manifest-path "$office_dir/Cargo.toml" --target-dir "$office_dir/target" --bin "$binary"
fi

# Both views read the same local collector. Leave it available when this window closes.
nohup python3 server.py --reuse </dev/null >/dev/null 2>&1 &
python3 - <<'PY'
import json, time
from urllib.request import urlopen
for _ in range(40):
    try:
        with urlopen("http://127.0.0.1:4781/api/health", timeout=0.5) as response:
            if json.load(response).get("service") == "pocket-office-skill-monitor":
                break
    except (OSError, ValueError):
        pass
    time.sleep(0.2)
else:
    raise SystemExit("The local Skill Monitor is unavailable on port 4781.")
PY

# Keep the main office's live hook socket available when opening a second window.
office_socket_dir="$(mktemp -d "${TMPDIR:-/tmp}/pocket-office-skills.XXXXXXXX")"
trap 'rmdir "$office_socket_dir" 2>/dev/null || true' EXIT
POCKET_OFFICE_OPEN_SKILLS=1 "$office_bin" run --socket "$office_socket_dir/office.sock"
