"""Read-only local dashboard for skills, harnesses and hook receipts."""

import argparse
import json
import sys
import threading
import time
import webbrowser
from datetime import datetime, time as midnight, timedelta
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.error import URLError
from urllib.parse import parse_qs, urlsplit
from urllib.request import urlopen
from zoneinfo import ZoneInfo

from activity import Activity, digest
from chat_preview import read_preview
from inventory import discover
from office import project


DIRECTORY = Path(__file__).resolve().parent
PORT = 4781
PACIFIC = ZoneInfo("America/Los_Angeles")
REFRESH = 15
FILES = {
    "/": ("index.html", "text/html; charset=utf-8"),
    "/monitor.css": ("monitor.css", "text/css; charset=utf-8"),
    "/monitor.js": ("monitor.js", "text/javascript; charset=utf-8"),
}
PERIODS = {"today": "Today", "week": "This week", "previous": "Last week", "month": "Last 30 days"}


def period_bounds(key, now):
    today = datetime.fromtimestamp(now, PACIFIC).date()
    monday = today - timedelta(days=today.weekday())
    first = {"today": today, "week": monday, "previous": monday - timedelta(days=7),
             "month": today - timedelta(days=29)}[key]
    start = datetime.combine(first, midnight(), PACIFIC).timestamp()
    end = datetime.combine(monday, midnight(), PACIFIC).timestamp() if key == "previous" else now
    return {"key": key, "label": PERIODS[key], "start": start, "end": end}


def public_fields(row, keys):
    return {key: row[key] for key in keys if key in row}


def hook_receipts(hooks, receipts, start, end):
    """Join only uniquely identified registrations; never infer success from an event alone."""
    result = [dict(hook) for hook in hooks]
    for hook in result:
        hook["lastSeen"] = None
        hook["lastResult"] = None
    for receipt in receipts:
        if not start <= receipt["at"] < end:
            continue
        matches = [hook for hook in result if hook["harness"] == receipt["harness"]
                   and hook["event"] == receipt["event"]
                   and (receipt.get("id") == hook["id"] or
                        (receipt.get("name") and receipt["name"] in
                         (hook["name"], hook.get("receiptName"), hook.get("receiptKey"))))]
        if len(matches) == 1:
            hook = matches[0]
            if hook["lastSeen"] is None or receipt["at"] >= hook["lastSeen"]:
                hook["lastSeen"] = receipt["at"]
                hook["lastResult"] = receipt["status"]
    return result


class Dashboard:
    def __init__(self):
        self.activity = Activity()
        self.lock = threading.Lock()
        self.inventory = None
        self.data = None
        self.checked = float("-inf")
        self.scanned_at = None
        self.since = None
        self.chat_paths = {}

    def chat_preview(self, key):
        with self.lock:
            selected = self.chat_paths.get(key)
            ignored = (self.inventory or {}).get("previewIgnorePrefixes", ())
        if selected is None:
            return {"state": "unavailable", "messages": []}
        path, harness = selected
        return read_preview(path, harness, ignored)

    def snapshot(self, key):
        with self.lock:
            now = time.time()
            period = period_bounds(key, now)
            if (self.data is None or self.since > period["start"]
                    or time.monotonic() - self.checked >= REFRESH):
                # Retain enough history for open views, bounded to the last 30 local dates.
                earliest = min(self.since or period["start"], period["start"])
                earliest = max(earliest, period_bounds("month", now)["start"])
                inventory = discover()
                data = self.activity.snapshot(inventory["skills"], earliest, inventory["hookMarkers"])
                observed_chats = {(e["harness"], e["chatId"]) for e in data["events"]}
                self.chat_paths = {
                    digest(harness, chat_id): (self.activity.transcripts[harness, chat_id], harness)
                    for harness, chat_id in observed_chats if (harness, chat_id) in self.activity.transcripts
                }
                self.inventory, self.data, self.since = inventory, data, earliest
                self.scanned_at = now
                self.checked = time.monotonic()
            observed = self.data
            setup = self.inventory
            start, end = period["start"], period["end"]
            events = [event for event in observed["events"] if start <= event["at"] < end]
            sources = {s["harness"]: s for s in observed["sources"]}
            harnesses = []
            for h in setup["harnesses"]:
                source = sources.get(h["name"], {})
                harnesses.append({**h, "lastSeen": source.get("lastSeen"),
                                  "activityStatus": source.get("status", "Unavailable"),
                                  "activityDetail": source.get("detail", "No activity reader for this harness.")})
            hooks = hook_receipts(setup["hooks"], observed.get("hooks", []), start, end)
            return {
                "generatedAt": self.scanned_at, "period": period, "refreshSeconds": REFRESH,
                "skills": [public_fields(s, ("id", "name", "trigger", "source", "harnesses", "status")) for s in setup["skills"]],
                "events": [dict(public_fields(e, ("id", "at", "skill", "harness", "agent", "chat", "chatId", "kind")),
                                chatKey=digest(e["harness"], e["chatId"]))
                           for e in sorted(events, key=lambda e: e["at"], reverse=True)],
                "hooks": [public_fields(h, ("id", "harness", "event", "name", "matcher", "source", "status", "detail", "lastSeen", "lastResult"))
                          for h in hooks],
                "harnesses": harnesses, "notes": [*setup.get("notes", []), *observed.get("notes", [])],
            }


class MonitorHandler(BaseHTTPRequestHandler):
    def reply(self, code, body, content_type):
        self.send_response(code)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        self.send_header("Content-Security-Policy", "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; object-src 'none'; base-uri 'none'")
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def do_GET(self):
        port = self.server.server_port
        if self.headers.get("Host") not in {f"127.0.0.1:{port}", f"localhost:{port}"}:
            return self.reply(403, b"Local access only.", "text/plain")
        route = urlsplit(self.path)
        if route.path == "/api/health":
            return self.reply(200, b'{"service":"pocket-office-skill-monitor"}', "application/json")
        if route.path in FILES:
            name, mime = FILES[route.path]
            return self.reply(200, (DIRECTORY / name).read_bytes(), mime)
        if route.path not in {"/api/dashboard", "/api/pocket-office", "/api/chat-preview"}:
            return self.reply(404, b"Not found.", "text/plain")
        if self.headers.get("Sec-Fetch-Site") == "cross-site":
            return self.reply(403, b"Open the local dashboard directly.", "text/plain")
        if route.path == "/api/chat-preview":
            if self.headers.get("Sec-Fetch-Site") not in {None, "none", "same-origin"}:
                return self.reply(403, b"Open the local dashboard directly.", "text/plain")
            token = parse_qs(route.query).get("key", [""])[0]
            preview = self.server.dashboard.chat_preview(token)
            return self.reply(200, json.dumps(preview).encode(), "application/json")
        key = parse_qs(route.query).get("period", ["week"])[0]
        if key not in PERIODS:
            return self.reply(400, b"Unknown period.", "text/plain")
        try:
            payload = self.server.dashboard.snapshot(key)
            if route.path == "/api/pocket-office":
                payload = project(payload)
            body = json.dumps(payload, ensure_ascii=True, separators=(",", ":")).encode()
        except Exception as exc:
            print(f"Snapshot failed: {type(exc).__name__}: {exc}", file=sys.stderr, flush=True)
            return self.reply(503, b'{"error":"Live sources could not be read."}', "application/json")
        return self.reply(200, body, "application/json")

    do_HEAD = do_GET

    def log_message(self, *_):
        pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=PORT)
    parser.add_argument("--open", action="store_true", help="Open the dashboard in your browser.")
    parser.add_argument("--reuse", action="store_true", help="Use the monitor already running on this port.")
    args = parser.parse_args()
    address = f"http://127.0.0.1:{args.port}"
    try:
        server = ThreadingHTTPServer(("127.0.0.1", args.port), MonitorHandler)
    except OSError:
        if not args.reuse:
            raise
        try:
            with urlopen(address + "/api/health", timeout=2) as response:
                if json.load(response).get("service") != "pocket-office-skill-monitor":
                    raise ValueError("Another service is using the monitor port.")
        except (URLError, ValueError) as exc:
            parser.exit(1, f"Cannot start the local monitor on {address}: {exc}\n")
        if args.open:
            webbrowser.open(address)
        return
    server.dashboard = Dashboard()
    print(f"Skill monitor: {address}", flush=True)
    if args.open:
        webbrowser.open(address)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
