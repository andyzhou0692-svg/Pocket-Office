#!/bin/sh
set -eu
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
cd "$(/usr/bin/dirname "$0")"

die() {
    printf '%s\n' "$*" >&2
    exit 1
}
executable() {
    case "$1" in
    /*) [ -f "$1" ] && [ -x "$1" ] ;;
    *) return 1 ;;
    esac
}

python=${POCKET_OFFICE_PYTHON:-/usr/bin/python3}
if ! executable "$python" || ! "$python" -I -c 'import sys; sys.exit(sys.version_info < (3, 11))'; then
    die 'This dashboard needs Python 3.11 or later. Set POCKET_OFFICE_PYTHON to the absolute path of an approved interpreter.'
fi

case "${1:-}" in
browser) exec "$python" server.py --reuse --open ;;
office) ;;
*) die 'Use either the office or browser dashboard shortcut.' ;;
esac

office=${POCKET_OFFICE_BIN:-}
if [ -z "$office" ]; then
    root=$(cd ../.. && pwd -P)
    for candidate in "${HOME:?}/.local/bin/pocket-office" \
        "$root/target/release/pocket-office" "$root/target/release/pixtuoid" \
        "$root/target/debug/pocket-office" "$root/target/debug/pixtuoid"; do
        if executable "$candidate"; then
            office=$candidate
            break
        fi
    done
fi
if ! executable "$office"; then
    die 'No prebuilt Pocket Office found. Set POCKET_OFFICE_BIN to the absolute path of an approved executable.'
fi

# Both views share this local collector; leave it available when the office closes.
nohup "$python" server.py --reuse </dev/null >/dev/null 2>&1 &
"$python" - <<'PY'
import json, time
from http.client import HTTPConnection, HTTPException
for _ in range(40):
    conn = HTTPConnection("127.0.0.1", 4781, timeout=0.5)
    try:
        conn.request("GET", "/api/health")
        response = conn.getresponse()
        if response.status == 200:
            health = json.load(response)
            if isinstance(health, dict) and health.get("service") == "pocket-office-skill-monitor":
                break
    except (OSError, HTTPException, ValueError):
        pass
    finally:
        conn.close()
    time.sleep(0.2)
else:
    raise SystemExit("The local Skill Monitor is unavailable on port 4781.")
PY

# Keep the primary office's hook socket available.
office_socket_dir=$(mktemp -d "${TMPDIR:-/tmp}/pocket-office-skills.XXXXXXXX")
trap 'rmdir "$office_socket_dir" 2>/dev/null || :' 0
POCKET_OFFICE_OPEN_SKILLS=1 "$office" run --socket "$office_socket_dir/office.sock"
