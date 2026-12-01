"""Local evidence of skill loads and hook output. Never return transcript text."""
from dataclasses import dataclass, field
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import sqlite3
import subprocess
import threading
import time
from urllib.parse import unquote

try:
    from compression import zstd
except ImportError:  # Native in Python 3.14. Plain logs still work on older installations.
    zstd = None

_SCAN_ERRORS = (OSError, EOFError) + ((zstd.ZstdError,) if zstd else ())
_PLUGIN_VERSION = re.compile(r'(/\.(?:codex|claude)/plugins/cache/[^/]+/[^/]+/)(?:\d+(?:\.\d+){1,3}|latest)(?=/)')


def epoch(value):
    try:
        return datetime.fromisoformat(value.replace('Z', '+00:00')).timestamp()
    except (TypeError, ValueError, AttributeError, OverflowError):
        return 0


def label(value):
    return ' '.join(value.split())[:150] if isinstance(value, str) else ''


def digest(*parts):
    return hashlib.sha256('\0'.join(map(str, parts)).encode()).hexdigest()[:28]


def working_dir(value):
    return unquote(str(value or '').removeprefix('file://'))


_PROJECT_FILE = re.compile(r'^(.*?)/((?:\.agents/skills|\.claude/skills|skills/vendor)/.+/SKILL\.md)$')


def declared_name(path):
    try:
        with path.open(encoding='utf-8') as stream:
            header = stream.read(4096).partition('\n---')[0]
        match = re.search(r'(?m)^name:\s*([^\r\n]+)', header) if header.startswith('---') else None
        return match[1].strip().strip("\"'").casefold() if match else ''
    except (OSError, UnicodeError):
        return ''


def common_git_dir(root):
    if not (root / '.git').exists():
        return None
    try:
        result = subprocess.run(['git', '-C', str(root), 'rev-parse', '--path-format=absolute',
                                 '--show-toplevel', '--git-common-dir'], capture_output=True, text=True, timeout=2)
        lines = result.stdout.splitlines()
        if result.returncode == 0 and len(lines) == 2 and Path(lines[0]).resolve() == root.resolve():
            return Path(lines[1]).resolve()
    except (OSError, subprocess.SubprocessError, UnicodeError):
        pass
    return None


class Catalog:
    def __init__(self, skills, hook_markers=()):
        self.hook_markers = hook_markers
        self.marker_bytes = {json.dumps(pattern.partition('{session_id}')[0], ensure_ascii=ascii_only)[1:-1].encode()
                             for _, _, pattern, _ in hook_markers for ascii_only in (True, False)}
        self.paths, self.names, self.aliases = {}, {}, {}
        self.qualified, self.packages = {}, {}
        self.git_dirs, self.project_files = {}, {}
        self.filenames = {'SKILL.md'}
        candidates = {}
        for skill in skills:
            sid = skill['id']
            names = {skill['name'].lower(), sid.lower()}
            for p in skill.get('paths', []):
                path = Path(p).expanduser()
                self.paths[str(path)] = sid
                # Installed plugin IDs are version-independent. Keep market, package and inner path exact.
                normalized, count = _PLUGIN_VERSION.subn(r'\1{version}', str(path))
                if count:
                    self.packages[normalized] = sid
                self.paths[os.path.realpath(path)] = sid
                located = self.project_file(path)
                if located:
                    self.project_files[located] = (sid, declared_name(path))
                self.filenames.add(path.name)
                names.add((path.parent.name if path.name == 'SKILL.md' else path.stem).lower())
            for harness, invocations in skill.get('invocationNames', {}).items():
                for alias in invocations:
                    self.qualified.setdefault((harness, alias.lower()), set()).add(sid)
                    names.add(alias.lower())
            self.aliases[sid] = names | {n.split(':')[-1] for n in names}
            for n in self.aliases[sid]:
                candidates.setdefault(n, set()).add(sid)
        self.names = {n: next(iter(ids)) for n, ids in candidates.items() if len(ids) == 1}
        self.markers = tuple(name.encode() for name in self.filenames if name != 'SKILL.md')

    def mentions(self, text):
        return '.md' in text and any(name in text for name in self.filenames)

    def project_file(self, path):
        match = _PROJECT_FILE.match(str(path))
        if not match:
            return None
        root = Path(match[1]).resolve()
        if root not in self.git_dirs:
            self.git_dirs[root] = common_git_dir(root)
        common = self.git_dirs[root]
        if common:
            physical = path.resolve()
            if physical.is_relative_to(root) and physical.is_file():
                return common, physical.relative_to(root)
        return None

    def path(self, value, cwd):
        if not isinstance(value, str) or os.path.basename(value) not in self.filenames:
            return None
        p = os.path.normpath(os.path.join(cwd, os.path.expanduser(value)))
        direct = self.paths.get(p) or self.paths.get(os.path.realpath(p)) or self.packages.get(
            _PLUGIN_VERSION.sub(r'\1{version}', p))
        if direct:
            return direct
        file = Path(p)
        registered = self.project_files.get(self.project_file(file))
        if registered and registered[1] and declared_name(file) == registered[1]:
            return registered[0]
        return None

    def name(self, value, harness='Claude'):
        name = str(value or '').lower().lstrip('/')
        exact = self.qualified.get((harness, name), set())
        if exact:
            return next(iter(exact)) if len(exact) == 1 else None
        return self.names.get(name) or self.names.get(name.split(':')[-1])

    def returned(self, skill, output):
        # Works on native text and on code-mode results containing JSON-escaped newlines.
        names = re.findall(r'(?:^|\n|\\n)\s*(?:\d+\s+)?name:\s*["\']?([\w.:-]+)', output, re.I)
        return any(name.lower() in self.aliases[skill] for name in names)


_READ = {'cat', 'head', 'tail', 'sed', 'nl', 'bat', 'less', 'more'}
_BRACE_LIST = re.compile(r'([^{}]*)\{([\w.-]+(?:,[\w.-]+){1,31})\}([^{}]*)')
_SEPS = re.compile(r'^[;&|<>()\n]+$')
_HEREDOC = re.compile(r'<<-?\s*["\']?(\w+)')
_JS_LITERAL = re.compile(r'''("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|`(?:\\.|[^`\\])*`)''', re.S)
_FAILED = re.compile(r'(?im)^.{0,240}SKILL\.md.{0,100}(?:no such file|permission denied|not found)|^.{0,120}(?:cannot open|cannot read|no such file|permission denied).{0,260}SKILL\.md')


def shell_reads(command, cwd, catalog):
    """Collect literal input operands of commands that print file contents."""
    if isinstance(command, list):
        if len(command) >= 3 and command[-2] in ('-c', '-lc', '-ilc'):
            command = command[-1]
        else:
            command = shlex.join(command)
    if not isinstance(command, str) or len(command) > 100000 or not catalog.mentions(command):
        return set(), False
    # Heredoc bodies often contain quoted examples or entire test fixtures.
    if '<<' in command:
        delimiter = None
        lines = []
        for line in command.splitlines():
            if delimiter is not None:
                if line.lstrip('\t') == delimiter:
                    delimiter = None
                continue
            match = _HEREDOC.search(line)
            if match:
                delimiter = match[1]
                line = line[:match.start()]
            lines.append(line)
        command = '\n'.join(lines)
    lexer = shlex.shlex(command, posix=True, punctuation_chars=';&|<>()\n')
    lexer.whitespace = ' \t\r'
    lexer.whitespace_split = True
    try:
        tokens = list(lexer)
    except ValueError:
        return set(), False
    groups, operators = [[]], []
    for token in tokens:
        if _SEPS.fullmatch(token):
            operators.append(token)
            groups.append([])
        else:
            groups[-1].append(token)
    found = set()
    expanded = False
    for index, group in enumerate(groups):
        if not group:
            continue
        if group[0] == '{' and len(group) > 1:
            group = group[1:]
        name = os.path.basename(group[0])
        following = operators[index] if index < len(operators) else ''
        # Filtering output, writing it elsewhere and shell conditionals don't prove a load.
        if name not in _READ or any(op in following for op in ('>', '|')):
            continue
        if name == 'sed' and ('-i' in group or not any(re.fullmatch(r'(?:\d+|\$)(?:,(?:\d+|\$))?p', g) for g in group)):
            continue
        for operand in group[1:]:
            brace = _BRACE_LIST.fullmatch(operand) if '{' in operand else None
            if brace:
                # Only literal alternatives. An independently returned header is required for each.
                expanded = True
                paths = [brace[1] + part + brace[3] for part in brace[2].split(',')]
            else:
                paths = [operand]
            for candidate in paths:
                skill = catalog.path(candidate, cwd)
                if skill:
                    found.add(skill)
    return found, not expanded and len([g for g in groups if g]) == 1


def wrapped_reads(code, cwd, catalog):
    """Older rollouts can lack native command receipts. Require the returned skill body."""
    if 'exec_command' not in code or len(code) > 100000 or not catalog.mentions(code):
        return set()
    skills = set()
    for match in _JS_LITERAL.finditer(code):
        literal = match[0][1:-1]
        if catalog.mentions(literal):
            literal = re.sub(r'\\(["\'`\\])', r'\1', literal)
            skills.update(shell_reads(literal, cwd, catalog)[0])
    return skills


@dataclass
class FileState:
    harness: str
    sid: str
    cutoff: float
    identity: tuple
    parent: str = ''
    cwd: str = ''
    agent: str = 'Main agent'
    title: str = ''
    custom_title: bool = False
    slash: tuple = ()
    born: float = 0
    last: float = 0
    offset: int = 0
    size: int = -1
    mtime: int = 0
    skip: bool = False
    bad: int = 0
    events: dict = field(default_factory=dict)
    hooks: dict = field(default_factory=dict)
    pending: dict = field(default_factory=dict)
    wrappers: dict = field(default_factory=dict)

    def event(self, key, skill, when, kind):
        if not skill or not key:
            return
        eid = digest(self.harness, key, skill, kind)
        self.events[eid] = dict(at=when, skill=skill, kind=kind, id=eid)

    def hook(self, key, event, name, when, status):
        if key is not None and event and name:
            self.hooks[(key, event, name)] = dict(event=event, name=name, at=when, status=status)


def meta(record, state):
    if record.get('id') != state.sid:
        return
    state.born = epoch(record.get('timestamp'))
    state.cwd = working_dir(record.get('cwd'))
    state.skip = record.get('thread_source') == 'guardian_review'
    source = record.get('source')
    spawn = (source.get('subagent', {}) if isinstance(source, dict) else {}).get('thread_spawn', {})
    state.parent = record.get('parent_thread_id') or spawn.get('parent_thread_id') or ''
    if state.parent or record.get('thread_source') == 'subagent':
        state.agent = label(spawn.get('agent_path') or record.get('agent_path') or record.get('agent_nickname') or spawn.get('agent_nickname') or record.get('agent_role')) or 'Subagent'
    elif record.get('thread_source') == 'automation':
        state.agent = 'Automation'


def output_text(output):
    if isinstance(output, list):
        return '\n'.join(block.get('text', '') for block in output if isinstance(block, dict) and isinstance(block.get('text'), str))
    return output if isinstance(output, str) else ''


def codex_record(obj, s, catalog, when, offset):
    d = obj['payload']
    kind = d.get('type')
    if d.get('thread_id') and d['thread_id'] != s.sid:
        return
    if obj.get('type') == 'event_msg':
        item = d.get('item') or {}
        if kind != 'item_completed' or item.get('type') != 'CommandExecution':
            return
        if item.get('exit_code', item.get('exitCode')) != 0:
            return
        cmd = item.get('command')
        skills, simple = shell_reads(cmd, working_dir(item.get('cwd')) or s.cwd, catalog)
        if not skills:
            return
        out = output_text(item.get('aggregated_output') or item.get('aggregatedOutput'))
        for skill in skills:
            if out.strip() and (catalog.returned(skill, out) or (simple and not _FAILED.search(out))):
                s.event(item.get('id'), skill, when, 'read')
                for pending in s.wrappers.values():
                    pending['seen'].add(skill)
                for pending in s.pending.values():
                    pending['seen'].add(skill)
        return
    if obj.get('type') != 'response_item':
        return
    call = d.get('call_id')
    if kind == 'message':
        for block in d.get('content') or []:
            if not isinstance(block, dict) or not isinstance(block.get('text'), str):
                continue
            message = block['text']
            if d.get('role') == 'user' and message.startswith('<skill>'):
                match = re.match(r'^<skill>\s*<name>[^<]+</name>\s*<path>([^<]+)</path>\s*(?:---|#)', message)
                if match:
                    s.event(d.get('id') or digest(s.sid, when, match[1]), catalog.path(match[1], s.cwd), when, 'invoke')
            if d.get('role') != 'developer':
                continue
            for line in message.splitlines():
                for event, name, pattern, mode in catalog.hook_markers:
                    marker = pattern.replace('{session_id}', s.sid)
                    if line.strip() == marker or (mode == 'prefix' and line.startswith(marker)):
                        s.hook(offset, event, name, when, 'Output observed')
        return
    if kind in ('custom_tool_call', 'function_call') and call:
        name = d.get('name') or ''
        if kind == 'custom_tool_call' and name == 'exec':
            skills = wrapped_reads(d.get('input') or '', s.cwd, catalog)
            if skills:
                s.wrappers[call] = dict(skills=skills, seen=set(), at=when)
        elif kind == 'function_call':
            args = d.get('arguments') or {}
            try:
                args = json.loads(args) if isinstance(args, str) else args
            except ValueError:
                return
            if not isinstance(args, dict):
                return
            skills, simple, method = set(), False, 'read'
            if name in ('exec_command', 'shell', 'shell_command'):
                skills, simple = shell_reads(args.get('cmd') or args.get('command'), working_dir(args.get('workdir')) or s.cwd, catalog)
            elif name.lower() in ('skill', 'invoke_skill'):
                skill = catalog.name(args.get('skill') or args.get('name'), 'Codex')
                skills, method = ({skill} if skill else set()), 'invoke'
            elif name.rsplit('__', 1)[-1].lower() in ('read_file', 'read'):
                skill = catalog.path(args.get('file_path') or args.get('path'), s.cwd)
                skills = {skill} if skill else set()
            if skills:
                s.pending[call] = dict(skills=skills, seen=set(), at=when, simple=simple, kind=method)
        return
    if kind in ('function_call_output', 'custom_tool_call_output'):
        entry = s.pending.pop(call, None) or s.wrappers.pop(call, None)
        if not entry:
            return
        out = output_text(d.get('output'))
        success = bool(re.search(r'(?:Process exited with code|Exit code:)\s*0\b', out, re.I))
        if re.search(r'(?:Process exited with code|Exit code:)\s*[1-9]\d*\b', out, re.I):
            return
        for skill in entry['skills'] - entry['seen']:
            if catalog.returned(skill, out) or (entry.get('simple') and success and not _FAILED.search(out)):
                s.event(call, skill, entry['at'], entry.get('kind', 'read'))


def receipt_name(command, fallback):
    name = label(command)
    if name.endswith(('...', '…')) and re.fullmatch(r'[\w ,.—…-]+', name):
        return name
    try:
        parts = shlex.split(name)
    except ValueError:
        parts = []
    return next((os.path.basename(p) for p in parts if re.search(r'\.(py|sh|cmd|js|mjs|ps1)$', p)), label(fallback))


def claude_record(obj, s, catalog, when, offset):
    sid = obj.get('sessionId')
    if sid and sid != s.sid:
        return
    agent = obj.get('agentId')
    if agent and s.agent == 'Main agent':
        # A nested worker has its own transcript. Ignore mirrored sidechain output in the parent.
        return
    s.cwd = working_dir(obj.get('cwd')) or s.cwd
    cat = obj.get('type')
    if cat == 'custom-title' or (cat == 'ai-title' and not s.custom_title):
        s.title = label(obj.get('customTitle') or obj.get('aiTitle')) or s.title
        s.custom_title |= cat == 'custom-title'
        return
    if obj.get('isSynthetic') or (obj.get('isSidechain') and s.agent == 'Main agent'):
        return
    if cat == 'attachment':
        a = obj.get('attachment') or {}
        kind = a.get('type')
        if kind in ('hook_success', 'hook_blocking_error', 'hook_non_blocking_error', 'hook_error'):
            s.hook(obj.get('uuid') or offset, a.get('hookEvent'),
                   receipt_name(a.get('command'), a.get('hookName')), when,
                   'Succeeded' if kind == 'hook_success' and a.get('exitCode', 0) == 0 else 'Failed')
        if kind == 'hook_additional_context' and a.get('hookEvent') == 'SessionStart':
            context = a.get('content')
            parts = context if isinstance(context, list) else [context]
            for part in parts:
                if isinstance(part, str):
                    for name in re.findall(r"full content of your ['`*]*([\w.-]+:[\w.-]+)['`*]* skill\b", part, re.I):
                        s.event(obj.get('uuid') or digest(s.sid, when, offset), catalog.name(name), when, 'automatic')
        return
    if cat not in ('assistant', 'user'):
        return
    blocks = (obj.get('message') or {}).get('content') or []
    if isinstance(blocks, str):
        blocks = [dict(type='text', text=blocks)]
    for b in blocks:
        if not isinstance(b, dict):
            continue
        kind = b.get('type')
        if obj.get('isMeta'):
            # Claude emits an actual skill body after expanding a slash command.
            if cat == 'user' and kind == 'text' and s.slash:
                text = b.get('text', '')
                match = re.match(r'^Base directory for this skill:\s*([^\n]+)\n', text)
                if match:
                    key, skill, requested = s.slash
                    dirname = match[1].strip().rstrip('/')
                    if catalog.path(dirname + '/SKILL.md', s.cwd) == skill or os.path.basename(dirname).lower() in catalog.aliases[skill]:
                        s.event(key, skill, requested, 'invoke')
                    s.slash = ()
            continue
        if cat == 'assistant' and kind == 'tool_use':
            args, name = b.get('input') or {}, b.get('name')
            skills, simple, method = set(), True, 'read'
            if name == 'Skill':
                skills, method = {catalog.name(args.get('skill'))}, 'invoke'
            elif name == 'Read':
                skills = {catalog.path(args.get('file_path'), s.cwd)}
            elif name == 'Bash':
                skills, simple = shell_reads(args.get('command'), s.cwd, catalog)
            skills.discard(None)
            if skills and b.get('id'):
                s.pending[b['id']] = dict(skills=skills, at=when, simple=simple, kind=method)
        elif cat == 'user' and kind == 'tool_result':
            entry = s.pending.pop(b.get('tool_use_id'), None)
            if entry and not b.get('is_error'):
                for skill in entry['skills']:
                    if entry['simple'] or catalog.returned(skill, output_text(b.get('content'))):
                        s.event(b['tool_use_id'], skill, entry['at'], entry['kind'])
        elif cat == 'user' and kind == 'text':
            text = b.get('text', '')
            s.slash = ()
            if text.startswith(('<command-message>', '<command-name>')):
                marker = re.search(r'<command-name>/([^<]+)</command-name>', text)
                skill = catalog.name(marker[1]) if marker else None
                if skill:
                    s.slash = (obj.get('uuid') or digest(s.sid, offset), skill, when)


_DATE = re.compile(rb'"timestamp"\s*:\s*"([^"]+)"')
_SID = re.compile(r'([\da-fA-F]{8}-(?:[\da-fA-F]{4}-){3}[\da-fA-F]{12})\.jsonl(?:\.zst)?$')
_CALL_TYPES = (b'CommandExecution', b'function_call', b'custom_tool_call', b'"message"')
def scan(path, s, byte_size, catalog):
    compressed = path.suffix == '.zst'
    cutoff_bytes = datetime.fromtimestamp(s.cutoff, timezone.utc).strftime('%Y-%m-%dT%H:%M:%S').encode()
    latest_stamp = b''
    with (zstd.open(path, 'rb') if compressed else path.open('rb')) as stream:
        if s.offset:
            stream.seek(s.offset)
        # A writer may be midway through the next record. Leave it for the next poll.
        while compressed or s.offset < byte_size:
            offset = s.offset
            line = stream.readline()
            if not line or not line.endswith(b'\n'):
                break
            s.offset += len(line)
            if s.harness == 'Codex':
                prefix = line[:600]
                if b'"session_meta"' in prefix[:160]:
                    try:
                        meta(json.loads(line)['payload'], s)
                    except (ValueError, KeyError, TypeError):
                        s.bad += 1
                    if s.skip:
                        break
                    continue
                match = _DATE.search(prefix[:175])
                if match:
                    if match[1][:19] < cutoff_bytes:
                        continue
                    latest_stamp = max(latest_stamp, match[1])
                if b'"response_item"' not in prefix[:185] and b'"event_msg"' not in prefix[:185]:
                    continue
                if not any(marker in prefix for marker in _CALL_TYPES):
                    continue
                if b'SKILL.md' not in line and not (b'.md' in line[:65536] and any(m in line[:65536] for m in catalog.markers)):
                    result = bool((s.pending or s.wrappers) and b'call_output' in prefix)
                    injected = b'"developer"' in prefix and any(m in line for m in catalog.marker_bytes)
                    named_call = b'function_call"' in prefix and any(n in prefix for n in (b'"skill"', b'"invoke_skill"'))
                    if not (result or injected or named_call):
                        continue
            try:
                obj = json.loads(line)
                when = epoch(obj.get('timestamp'))
                if s.harness == 'Claude' and obj.get('type') in ('ai-title', 'custom-title'):
                    claude_record(obj, s, catalog, when, offset)
                    continue
                # A fork can carry its parent's pre-creation history verbatim.
                if when < max(s.born, s.cutoff):
                    continue
                s.last = max(when, s.last)
                if s.harness == 'Codex':
                    codex_record(obj, s, catalog, when, offset)
                else:
                    claude_record(obj, s, catalog, when, offset)
            except (ValueError, KeyError, TypeError, AttributeError, RecursionError):
                s.bad += 1
    if latest_stamp:
        s.last = max(s.last, epoch(latest_stamp.decode('ascii', errors='replace')))


class Activity:
    """In-memory append-only index. Transcript and native title stores are read-only."""
    def __init__(self, codex_root=None, claude_root=None):
        self.codex_root = Path(codex_root or os.environ.get('CODEX_HOME') or Path.home() / '.codex')
        self.claude_root = Path(claude_root or Path(os.environ.get('CLAUDE_CONFIG_DIR') or Path.home() / '.claude') / 'projects')
        self.files = {}
        self.transcripts = {}
        self.signature = None
        self.titles = {}
        self.title_version = None
        self.lock = threading.Lock()

    def update_titles(self):
        index = self.codex_root / 'session_index.jsonl'
        states = sorted(self.codex_root.glob('state_*.sqlite'), key=lambda p: p.stat().st_mtime, reverse=True)
        db = states[0] if states else None
        paths = [index] + ([db, Path(str(db) + '-wal')] if db else [])
        version = tuple((str(p), p.stat().st_mtime_ns) for p in paths if p.is_file())
        if version == self.title_version:
            return
        titles = {}
        if db:
            try:
                connection = sqlite3.connect(db.as_uri() + '?mode=ro', uri=True, timeout=0.2)
                try:
                    for sid, name in connection.execute("SELECT id, name FROM threads WHERE name IS NOT NULL"):
                        if label(name):
                            titles[sid] = label(name)
                finally:
                    connection.close()
            except sqlite3.Error:
                pass
        if index.is_file():
            with index.open('rb') as stream:
                for line in stream:
                    try:
                        obj = json.loads(line)
                        if isinstance(obj.get('id'), str) and label(obj.get('thread_name')):
                            titles[obj['id']] = label(obj['thread_name'])
                    except (ValueError, AttributeError):
                        continue
        self.titles, self.title_version = titles, version

    def snapshot(self, skills, since_timestamp, hook_markers=()):
        with self.lock:
            return self._snapshot(skills, max(float(since_timestamp), time.time() - 35 * 86400), tuple(hook_markers))

    def _snapshot(self, skills, since, hook_markers):
        signature = tuple(sorted((s['id'], s['name'], tuple(sorted(s.get('paths', []))),
                                  tuple(sorted((h, tuple(sorted(n))) for h, n in s.get('invocationNames', {}).items()))) for s in skills))
        signature = (signature, hook_markers)
        if signature != self.signature:
            self.files.clear()
            self.catalog = Catalog(skills, hook_markers)
            self.signature = signature
        errors = {'Codex': set(), 'Claude': set()}
        try:
            self.update_titles()
        except OSError:
            errors['Codex'].add('some chat titles unavailable')
        live = {}
        transcripts = {}
        counts = {'Codex': 0, 'Claude': 0}
        roots = {'Codex': [self.codex_root / 'sessions', self.codex_root / 'archived_sessions'],
                 'Claude': [self.claude_root]}
        for harness, locations in roots.items():
            if not any(root.is_dir() for root in locations):
                errors[harness].add('transcript folder unavailable')
            for root in locations:
                if not root.is_dir():
                    continue
                try:
                    for path in root.rglob('*.jsonl*'):
                        if path.suffix not in ('.zst', '.jsonl'):
                            continue
                        match = _SID.search(path.name)
                        worker = harness == 'Claude' and 'subagents' in path.parts and path.name.startswith('agent-')
                        if not match and not worker:
                            continue
                        try:
                            stat = path.stat()
                            if match and not worker and not path.is_symlink():
                                identity = (harness, match[1])
                                # When an archive and live copy coexist, use the latest one.
                                candidate = (stat.st_mtime_ns, path.suffix == '.jsonl', path)
                                if identity not in transcripts or candidate > transcripts[identity]:
                                    transcripts[identity] = candidate
                            if stat.st_mtime < since:
                                continue
                            if path.suffix == '.zst' and zstd is None:
                                errors[harness].add('compressed archives require Python 3.14')
                                continue
                            sid = path.parents[1].name if worker else match[1]
                            identity = (stat.st_dev, stat.st_ino)
                            old = self.files.get(path)
                            if (old is None or old.identity != identity or since < old.cutoff or stat.st_size < old.size
                                    or (old.mtime != stat.st_mtime_ns and stat.st_size == old.size)):
                                old = FileState(harness, sid, since, identity)
                                if worker:
                                    old.agent = 'Subagent ' + path.stem.removeprefix('agent-')
                            live[path] = old
                            if not old.skip and (old.mtime != stat.st_mtime_ns or old.size != stat.st_size):
                                scan(path, old, stat.st_size, self.catalog)
                            old.size, old.mtime = stat.st_size, stat.st_mtime_ns
                            if not old.skip:
                                counts[harness] += 1
                            if old.bad:
                                errors[harness].add('some transcript records unreadable')
                        except _SCAN_ERRORS:
                            errors[harness].add('some transcript files unreadable')
                except OSError:
                    errors[harness].add('some transcript folders unreadable')
        self.files = live
        self.transcripts = {identity: candidate[2] for identity, candidate in transcripts.items()}
        parents = {s.sid: s.parent for s in live.values() if s.parent}
        titles = {(s.harness, s.sid): s.title for s in live.values() if s.title}
        titles.update({('Codex', sid): title for sid, title in self.titles.items()})
        events, hooks, last = {}, {}, dict.fromkeys(roots, 0)
        # For duplicated native IDs, retain the older owning session ahead of its fork.
        for s in sorted(live.values(), key=lambda state: state.born):
            if s.skip:
                continue
            sid, seen = s.sid, set()
            while s.harness == 'Codex' and sid in parents and sid not in seen:
                seen.add(sid)
                sid = parents[sid]
            title = titles.get((s.harness, sid)) or f'{s.harness} chat · {sid[:8]}'
            last[s.harness] = max(last[s.harness], s.last)
            for key, event in s.events.items():
                if event['at'] >= since:
                    events.setdefault(key, dict(event, harness=s.harness, agent=s.agent, chat=title, chatId=sid))
            for key, hook in s.hooks.items():
                if hook['at'] >= since:
                    hooks[(s.harness, s.sid, key)] = dict(hook, harness=s.harness, chatId=sid)
        sources = []
        for harness in roots:
            count = counts[harness]
            problems = errors[harness]
            status = ('unavailable' if not count else 'partial') if problems else 'live'
            detail = f'{count} native transcript files in scope across local projects and subagents'
            if problems:
                detail += ' · ' + ', '.join(sorted(problems))
            sources.append(dict(harness=harness, status=status, detail=detail, lastSeen=last[harness] or None))
        return dict(events=sorted(events.values(), key=lambda e: (e['at'], e['id']), reverse=True),
                    hooks=sorted(hooks.values(), key=lambda h: h['at'], reverse=True), sources=sources)
