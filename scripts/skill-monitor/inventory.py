"""Read the local skill catalog and hook registrations without starting a harness."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import sqlite3
import tomllib


REPO = Path(__file__).resolve().parents[2]


def read_config(path, notes, required=False):
    try:
        with path.open("rb") as stream:
            data = tomllib.load(stream) if path.suffix == ".toml" else json.load(stream)
        if not isinstance(data, dict):
            raise ValueError
        return data
    except (OSError, ValueError) as exc:
        if required or not isinstance(exc, FileNotFoundError):
            notes.append(f"Could not inspect {path.name} in {path.parent.name}.")
        return {}


def read_skill(path):
    """Read just the header. Some older authored guides use a Purpose paragraph."""
    with path.open(encoding="utf-8-sig") as stream:
        header = stream.read(24576)
    match = re.match(r"---[ \t]*\n(.*?)\n---(?:\n|$)", header, re.S)
    fields = {}
    if match:
        for field in ("name", "description"):
            value = re.search(rf"^{field}:[ \t]*(.*(?:\n[ \t]+[^\n]*)*)", match[1], re.M)
            if value:
                lines = value[1].splitlines()
                if lines and lines[0].strip() in ("|", ">", "|-", ">-", "|+", ">+"):
                    lines = lines[1:]
                content = " ".join(line.strip() for line in lines).strip()
                if len(content) >= 2 and content[0] == content[-1] and content[0] in "\"'":
                    content = content[1:-1].replace('\\"', '"').replace("''", "'")
                fields[field] = content
    purpose = re.search(r"^\*\*Purpose:\*\*\s*(.+)", header, re.M)
    name = fields.get("name") or (path.parent.name if path.name == "SKILL.md" else path.stem)
    trigger = fields.get("description") or (purpose[1].strip() if purpose else "No trigger is declared in this file.")
    return name, trigger


def short_id(value):
    return hashlib.sha256(value.encode()).hexdigest()[:18]


def parse_catalog(body):
    roots = dict(re.findall(r"^- `(r\d+)` = `([^`]+)`\s*$", body, re.M))
    entries = {}
    for name, location in re.findall(r"^- ([^\n]+?): [^\n]*?\(file: ([^\n]+?)\)\s*$", body, re.M):
        first, _, tail = location.partition("/")
        path = Path(roots[first]) / tail if first in roots else Path(location)
        if path.is_absolute() and path.name == "SKILL.md":
            entries[path] = name
    return entries


def host_catalog(codex, repo):
    """Select the startup catalog in the newest retained root chat for this checkout."""
    databases = sorted(codex.glob("state_*.sqlite"), key=lambda p: p.stat().st_mtime, reverse=True)
    for db in databases:
        try:
            connection = sqlite3.connect(db.as_uri() + "?mode=ro", uri=True, timeout=0.5)
            try:
                rows = connection.execute(
                    "SELECT rollout_path FROM threads WHERE cwd=? AND thread_source='user' "
                    "AND rollout_path IS NOT NULL ORDER BY created_at DESC LIMIT 5", (str(repo),)
                ).fetchall()
            finally:
                connection.close()
        except sqlite3.Error:
            continue
        for (filename,) in rows:
            try:
                with Path(filename).open("rb") as stream:
                    for _ in range(32):
                        line = stream.readline(2_000_000)
                        if not line or not line.endswith(b"\n"):
                            break
                        record = json.loads(line)
                        payload = record.get("payload") or {}
                        if record.get("type") != "response_item" or payload.get("role") != "developer":
                            continue
                        for block in payload.get("content", []):
                            body = block.get("text", "")
                            if "<skills_instructions>" in body:
                                catalog = parse_catalog(body)
                                if catalog:
                                    return catalog, str(record.get("timestamp") or "")[:10]
            except (OSError, ValueError, TypeError):
                continue
    return {}, ""


def active_bucket_manifests(root):
    # Marker files name the signed-in account buckets. Other accounts can remain on disk.
    for marker in sorted(root.glob(".bucket-*")):
        bucket = root / marker.name.removeprefix(".bucket-")
        if (bucket / "manifest.json").is_file():
            yield bucket / "manifest.json"


def claude_listing(claude, repo):
    folder = claude / "projects" / re.sub(r"[^a-zA-Z0-9]", "-", str(repo))
    for file in sorted(folder.glob("*.jsonl"), key=lambda f: f.stat().st_mtime, reverse=True)[:25]:
        try:
            with file.open("rb") as stream:
                for _ in range(64):
                    line = stream.readline(2_000_000)
                    if not line or not line.endswith(b"\n"):
                        break
                    if b'"skill_listing"' not in line:
                        continue
                    row = json.loads(line)
                    listing = row.get("attachment", {})
                    if listing.get("type") != "skill_listing" or not listing.get("isInitial"):
                        continue
                    names = set(listing.get("names", []))
                    if names:
                        # Long catalogs omit some descriptions for context budget. Explicit names
                        # still establish availability; use installed bodies for their triggers.
                        parsed = dict.fromkeys(names, "")
                        parsed.update({name: desc.strip() for name, desc in re.findall(
                            r"^- ([\w.:-]+): ([^\n]+)", listing.get("content", ""), re.M) if name in names})
                        return parsed, str(row.get("timestamp") or "")[:10]
        except (OSError, ValueError, TypeError):
            continue
    return {}, ""


def package_paths(root, declared):
    """Only allow component paths inside the installed package."""
    for item in declared if isinstance(declared, list) else [declared]:
        if isinstance(item, str):
            path = (root / item).resolve()
            if path.is_relative_to(root.resolve()):
                yield path


def command_key(hook):
    if hook.get("type") == "mcp_tool":
        return str(hook.get("tool", ""))
    command = str(hook.get("command", ""))
    scripts = re.findall(r"([\w.+-]+\.(?:py|sh|bash|cmd|js|mjs|cjs|pl|rb|txt))(?=[\s\"']|$)", command)
    if scripts:
        return scripts[-1]
    # Path and bare executable cases. Never emit arbitrary shell commands or arguments.
    tokens = re.findall(r"(?:^|\s)[\"']?((?:/[\w./-]+/)?[\w.-]+)[\"']?(?=\s|$)", command)
    return Path(tokens[0]).name if tokens else ""


def register_hooks(rows, config, harness, source, filename, *, disabled=False, trust=None):
    for event, groups in config.items():
        if not isinstance(groups, list):
            continue
        for group_index, group in enumerate(groups):
            if not isinstance(group, dict):
                continue
            for index, hook in enumerate(group.get("hooks", [])):
                if not isinstance(hook, dict):
                    continue
                kind = str(hook.get("type", "command"))
                key = command_key(hook)
                message = str(hook.get("statusMessage") or "")
                if kind == "mcp_tool":
                    name = f"{hook.get('server', 'MCP')}.{key}"
                else:
                    name = key or (kind.capitalize() + " hook")
                state_event = re.sub(r"(?<!^)(?=[A-Z])", "_", event).lower()
                trust_id = f"{filename}:{state_event}:{group_index}:{index}"
                state = (trust or {}).get(trust_id, {})
                status = "Disabled" if disabled or state.get("enabled") is False else "Configured"
                detail = message.strip(".…") or ("MCP tool" if kind == "mcp_tool" else f"{kind.capitalize()} registration")
                if status == "Configured" and key and kind == "command":
                    # Inspect only literal absolute targets. Skip dynamic shell expressions.
                    literal = re.search(r"(?:^|\s)[\"']?(/[^$\"'\s]*?/" + re.escape(key) +
                                        r")[\"']?(?=\s|$)", str(hook.get("command", "")))
                    if literal and not Path(literal[1]).is_file():
                        status = "Target missing"
                if state.get("trusted_hash"):
                    detail += ". Local trust record present"
                if hook.get("timeout") is not None:
                    detail += f". Timeout {hook['timeout']} s"
                rows.append({
                    "id": short_id(f"{harness}|{source}|{event}|{group_index}|{index}"),
                    "harness": harness, "event": event, "name": name, "matcher": group.get("matcher") or "All",
                    "source": source, "status": status, "detail": detail, "receiptName": message, "receiptKey": key,
                })


def discover(repo=None, home=None, vault=None):
    home = Path(home or Path.home()).resolve()
    notes, hooks, skills = [], [], {}
    config_home = Path(os.environ.get("XDG_CONFIG_HOME") or home / ".config").expanduser()
    user_options = read_config(config_home / "pocket-office/skill-monitor.json", notes)
    default_project = user_options.get("project")
    if not isinstance(default_project, str):
        default_project = None
    repo = Path(repo or os.environ.get("POCKET_OFFICE_SKILL_PROJECT") or default_project or REPO).expanduser().resolve()
    codex = Path(os.environ.get("CODEX_HOME") or home / ".codex")
    claude = Path(os.environ.get("CLAUDE_CONFIG_DIR") or home / ".claude")
    catalog, catalog_date = host_catalog(codex, repo)
    claude_names, claude_date = claude_listing(claude, repo)

    def add(path, source, harness=None, identity=None, invocation=None):
        path = Path(path)
        try:
            real = path.resolve(strict=True)
            if harness == "Codex" and real in disabled_skills:
                return
            if real not in skills:
                name, trigger = read_skill(real)
                # Preserve the same ID across upgrades of an installed plugin.
                stable = identity or (str(real.relative_to(repo)) if real.is_relative_to(repo) else str(real))
                skills[real] = dict(id=short_id(stable), name=name, trigger=trigger, source=source,
                                    harnesses=[], paths=[str(real)], invocationNames={})
            row = skills[real]
            if harness and harness not in row["harnesses"]:
                row["harnesses"].append(harness)
            if str(path) not in row["paths"]:
                row["paths"].append(str(path))
            if harness:
                aliases = row["invocationNames"].setdefault(harness, [])
                alias = invocation or row["name"]
                if alias not in aliases:
                    aliases.append(alias)
        except (OSError, UnicodeError, RuntimeError):
            notes.append(f"Could not read {path.parent.name}/{path.name} from {source}.")

    def add_root(root, source, harness, excluded=()):
        for path in sorted(root.glob("*/SKILL.md")):
            if not path.parent.name.startswith(".") and path.resolve() not in excluded:
                add(path, source, harness)

    def plugin(root, label, harness, identity, disabled=False, catalog_only=False):
        subdir = ".codex-plugin" if harness == "Codex" else ".claude-plugin"
        manifest = read_config(root / subdir / "plugin.json", notes)
        if not manifest:
            notes.append(f"No readable package manifest for {label}.")
            return
        declared = manifest.get("skills", "./skills")
        for directory in package_paths(root, declared):
            files = [directory] if directory.is_file() else sorted(directory.glob("*/SKILL.md"))
            for path in files:
                if path.name != "SKILL.md" or (catalog_only and path not in catalog):
                    continue
                invocation = catalog.get(path) if harness == "Codex" else f"{manifest.get('name', root.parent.name)}:{path.parent.name}"
                add(path, label, harness, f"{identity}/{path.relative_to(root)}", invocation)
        inline = manifest.get("hooks")
        definitions = []
        if isinstance(inline, dict):
            definitions.append((inline, root))
        defaults = [root / "hooks/hooks.json"] if harness == "Claude" else []
        for file in dict.fromkeys(defaults + list(package_paths(root, inline))):
            if file.is_file():
                definitions.append((read_config(file, notes), file))
        for definition, file in definitions:
            register_hooks(hooks, definition.get("hooks", {}), harness, label, file, disabled=disabled)

    codex_user = read_config(codex / "config.toml", notes)
    codex_project = read_config(repo / ".codex/config.toml", notes)
    disabled_skills = set()
    for cfg in (codex_user, codex_project):
        for rule in cfg.get("skills", {}).get("config", []):
            if isinstance(rule, dict) and isinstance(rule.get("path"), str):
                path = Path(rule["path"]).expanduser().resolve()
                if path.is_dir():
                    path = path / "SKILL.md"
                if rule.get("enabled") is False:
                    disabled_skills.add(path)
                elif rule.get("enabled") is True:
                    disabled_skills.discard(path)

    add_root(repo / ".claude/skills", "Project", "Claude")
    add_root(repo / ".agents/skills", "Project", "Codex", disabled_skills)
    add_root(claude / "skills", "Personal · Claude", "Claude")
    for root in (home / ".agents/skills", codex / "skills"):
        add_root(root, "Personal · Codex", "Codex", disabled_skills)

    plugin_cache = codex / "plugins/cache"
    catalog_packages = {}
    stale_paths = []
    for path, invocation in catalog.items():
        if not path.is_file():
            stale_paths.append(invocation)
            continue
        if path.is_relative_to(plugin_cache):
            parts = path.relative_to(plugin_cache).parts
            if len(parts) >= 5:
                market, name, version = parts[:3]
                catalog_packages[(name, market)] = plugin_cache / market / name / version
                continue
        if path.is_relative_to(repo):
            source = "Project plugin · " + invocation.split(":")[0] if "/plugins/" in str(path) else "Project"
        elif path.is_relative_to(codex / "skills/.system"):
            source = "System · Codex"
        else:
            source = "Personal · Codex"
        add(path, source, "Codex", invocation=invocation)
    if catalog:
        notes.append(f"Codex host skill exposure comes from a retained project startup catalog dated {catalog_date}.")
        if stale_paths:
            notes.append("Advertised Codex files since removed or moved: " + ", ".join(sorted(stale_paths)) + ".")
        unlisted = [p.parent.name for p in (codex / "skills/.system").glob("*/SKILL.md") if p not in catalog]
        if unlisted:
            notes.append("System files outside the retained Codex chat catalog: " + ", ".join(sorted(unlisted)) + ".")
    else:
        notes.append("No retained Codex startup catalog was available. Remote and system skill visibility is unverified.")
        add_root(codex / "skills/.system", "System files · visibility unverified", None, disabled_skills)

    claude_settings = []
    for filename, source in ((claude / "settings.json", "Personal"), (repo / ".claude/settings.json", "Project"),
                             (repo / ".claude/settings.local.json", "Project local")):
        claude_settings.append((filename, source, read_config(filename, notes)))
    enabled_plugins = {}
    claude_off = False
    for _, _, config in claude_settings:
        enabled_plugins.update(config.get("enabledPlugins", {}))
        claude_off = config.get("disableAllHooks", claude_off)
    for filename, source, config in claude_settings:
        register_hooks(hooks, config.get("hooks", {}), "Claude", source, filename, disabled=claude_off)

    registry = read_config(claude / "plugins/installed_plugins.json", notes)
    for full_name, installs in registry.get("plugins", {}).items():
        if enabled_plugins.get(full_name) is not True:
            continue
        matches = [item for item in installs if item.get("scope") in ("user", "managed")
                   or item.get("projectPath") == str(repo)]
        if not matches:
            continue
        # Prefer a project override when the same plugin has both user and project installations.
        current = max(matches, key=lambda item: (item.get("projectPath") == str(repo), item.get("lastUpdated", "")))
        root = Path(current["installPath"])
        label = "Claude plugin · " + full_name.split("@")[0]
        plugin(root, label, "Claude", "claude-plugin/" + full_name, disabled=claude_off)

    for manifest in active_bucket_manifests(claude / "skills/synced"):
        for item in read_config(manifest, notes).get("skills", []):
            name = item.get("name", "")
            if isinstance(name, str) and name and name == Path(name).name:
                path = manifest.parent / name / "SKILL.md"
                alias = "anthropic-skills:" + name
                confirmed = alias in claude_names
                add(path, "Claude account sync" if confirmed else "Claude account sync · visibility unverified",
                    "Claude" if confirmed else None, invocation=alias)
    for manifest in active_bucket_manifests(claude / "plugins/synced"):
        for item in read_config(manifest, notes).get("plugins", []):
            name = item.get("name", "")
            if name and name == Path(name).name:
                for path in sorted((manifest.parent / name / "skills").glob("*/SKILL.md")):
                    alias = f"{name}:{path.parent.name}"
                    confirmed = alias in claude_names
                    label = "Claude account plugin · " + (name if confirmed else "visibility unverified")
                    add(path, label, "Claude" if confirmed else None, invocation=alias)

    matched = {name for skill in skills.values() for name in skill["invocationNames"].get("Claude", [])}
    for name, trigger in claude_names.items():
        if name in matched:
            continue
        if any(not enabled and full_name.split("@")[0] == name.split(":")[0]
               for full_name, enabled in enabled_plugins.items()):
            continue
        # The harness advertised the entry without a matching local package.
        # Keep that provenance instead of assuming every such entry is built-in.
        skills["claude-host/" + name] = dict(id=short_id("claude-host/" + name), name=name,
                                             trigger=trigger or "The retained skill list omitted the trigger.",
                                             source="Host catalog · Claude", harnesses=["Claude"],
                                             paths=[], invocationNames={"Claude": [name]})
    if claude_names:
        notes.append(f"Claude host skill exposure comes from a retained project skill listing dated {claude_date}.")
    else:
        notes.append("No retained Claude skill listing was available. Session-only skills are unverified.")

    codex_off = codex_project.get("features", {}).get("hooks", codex_user.get("features", {}).get("hooks")) is False
    trust = codex_user.get("hooks", {}).get("state", {})
    for filename, cfg, scope in ((codex / "config.toml", codex_user, "Personal"),
                                (repo / ".codex/config.toml", codex_project, "Project")):
        register_hooks(hooks, cfg.get("hooks", {}), "Codex", scope, filename, disabled=codex_off, trust=trust)
        hook_file = filename.parent / "hooks.json"
        register_hooks(hooks, read_config(hook_file, notes).get("hooks", {}), "Codex",
                       scope + " hooks.json", hook_file, disabled=codex_off, trust=trust)
    enabled_codex = {**codex_user.get("plugins", {}), **codex_project.get("plugins", {})}
    selected = dict(catalog_packages)
    for full_name, settings in enabled_codex.items():
        name, sep, market = full_name.partition("@")
        if not sep or settings.get("enabled") is not True or (name, market) in selected:
            continue
        if any(name == pkg for pkg, _ in catalog_packages):
            continue  # The host selected an implementation from another marketplace.
        base = plugin_cache / market / name
        candidates = {f.parent.parent.resolve() for f in base.glob("*/.codex-plugin/plugin.json")}
        if (base / "latest/.codex-plugin/plugin.json").is_file():
            selected[(name, market)] = (base / "latest").resolve()
        elif len(candidates) == 1:
            selected[(name, market)] = candidates.pop()
        elif candidates:
            notes.append(f"Multiple installed {name} versions lack a selected version in the local catalog.")
    for (name, market), root in selected.items():
        full_name = f"{name}@{market}"
        if enabled_codex.get(full_name, {}).get("enabled") is False:
            continue
        plugin(root, f"Codex plugin · {name}", "Codex", "codex-plugin/" + full_name, codex_off, bool(catalog))

    notify = codex_project.get("notify", codex_user.get("notify"))
    if isinstance(notify, list) and notify and isinstance(notify[0], str):
        key = Path(notify[0]).name
        hooks.append(dict(id=short_id("codex-notify"), harness="Codex", event="agent-turn-complete", name=key,
                          matcher="All", source="Legacy notify", status="Configured",
                          detail="Separate turn-completion notification in config.toml.", receiptName="", receiptKey=key))

    if vault is None:
        try:
            vault_line = re.search(r"(?m)^- Vault: `([^`]+)`", (repo / "CLAUDE.md").read_text())
            vault = Path(vault_line[1]) if vault_line else None
        except OSError:
            pass
    if vault and (Path(vault) / "skills").is_dir():
        root = Path(vault) / "skills"
        for path in sorted([*root.glob("*/SKILL.md"), *root.glob("*.md")]):
            if not any(part.startswith(("_", ".")) for part in path.relative_to(root).parts):
                add(path, "Vault · reference", None)
    elif vault:
        notes.append("Vault skills directory unavailable.")
    notes.append("Reference guides are available by file path. Archived packages and marketplace catalogs are excluded.")
    for row in skills.values():
        row["harnesses"].sort()
        if row["source"] == "Vault · reference":
            row["status"] = "Reference only"
        elif not row["harnesses"]:
            row["status"] = "Session availability unverified"
        elif not row["paths"]:
            row["status"] = "Observed in host catalog"
        else:
            row["status"] = "Installed"
    harnesses = []
    for name, path, config in (("Codex", repo / ".codex/hooks.json", codex / "config.toml"),
                               ("Claude", repo / ".claude/settings.json", claude / "settings.json")):
        present = [label for label, file in (("project", path), ("user", config)) if file.is_file()]
        harnesses.append(dict(name=name, status="Configured" if present else "Unverified",
                              detail=f"{' and '.join(present).capitalize()} configuration present." if present
                              else "No local configuration found."))
    local = {**user_options, **read_config(repo / ".pocket-office/skill-monitor.json", notes)}
    markers = []
    configured = {(h["event"], h["receiptKey"]) for h in hooks if h["harness"] == "Codex"}
    declared = local.get("codexHookOutput")
    for item in declared if isinstance(declared, list) else ():
        if not isinstance(item, dict):
            continue
        event, name, line = (item.get(key) for key in ("event", "name", "line"))
        mode = item.get("match", "exact")
        if (all(isinstance(v, str) and v for v in (event, name, line)) and len(line) <= 1024
                and "\n" not in line and mode in ("exact", "prefix") and (event, name) in configured):
            markers.append((event, name, line, mode))
    ignored = local.get("previewIgnorePrefixes")
    ignored = tuple(v for v in ignored if isinstance(v, str) and v) if isinstance(ignored, list) else ()
    return dict(skills=sorted(skills.values(), key=lambda r: (r["name"].lower(), r["source"], r["id"])),
                hooks=hooks, harnesses=harnesses, notes=list(dict.fromkeys(notes)),
                hookMarkers=tuple(markers), previewIgnorePrefixes=ignored)
