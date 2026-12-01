"""Read up to two completed human exchanges from a selected native root transcript."""
from collections import deque
import json
from pathlib import Path
import re
from codex_messages import automation_prompt, visible_turn

try:
    from compression import zstd
except ImportError:
    zstd = None


_ERRORS = (OSError, EOFError, ValueError) + ((zstd.ZstdError,) if zstd else ())
_METADATA = re.compile(r'^\s*\[[^\]\n]*·\s*\w+:[^\]\n]*\]\s*\n'
                       r'(?:\s*\*?[\w ]+:\s*[^\n]+·\s*[\w ]+:[^\n]+\n*)?')
_GENERATED = re.compile(
    r"^(?:#\s*(?:AGENTS|CLAUDE)\.md instructions\b|Base directory for this skill:|"
    r"This session is being continued from a previous conversation|\[Request interrupted|"
    r"\[This message was sent automatically|Message Type: (?:NEW_TASK|MESSAGE))",
    re.I,
)
_TAG = re.compile(r'^<(?:[a-z][\w:.-]*(?:\s|>|/))', re.I)
_FILE_REQUEST = re.compile(r'^#{1,3}\s+My request(?: for Codex)?:\s*$', re.I | re.M)
_THREAD = re.compile(r'[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}', re.I)


def unavailable():
    return {'state': 'unavailable', 'messages': []}


def excerpt(text, role, ignored_prefixes):
    if not isinstance(text, str):
        return ''
    text = text.strip()
    if role == 'assistant':
        text = _METADATA.sub('', text).strip()
    if role == 'user' and text.startswith('# Files mentioned by the user:'):
        heading = _FILE_REQUEST.search(text)
        text = text[heading.end():].strip() if heading else ''
    if not text or text.startswith(ignored_prefixes) or _GENERATED.match(text) or _TAG.match(text) or automation_prompt(text):
        return ''
    # Keep the words of the excerpt. Render visible link labels and inline Markdown as plain text.
    text = re.sub(r'\[([^\]\n]+)\]\((?:[^()\n]|\([^()\n]*\))*\)', r'\1', text)
    text = re.sub(r'\*\*(.+?)\*\*', r'\1', text)
    text = re.sub(r'`([^`\n]+)`', r'\1', text)
    text = ' '.join(text.split())
    if len(text) <= 340:
        return text
    clipped = text[:339].rsplit(' ', 1)[0]
    return (clipped or text[:339]).rstrip() + '…'


def pair(question, answer):
    return [{'role': 'user', 'text': question}, {'role': 'assistant', 'text': answer}]


def records(stream, codex):
    for line in stream:
        if not line.endswith(b'\n'):
            continue
        if codex and b'"event_msg"' not in line[:250]:
            continue
        if codex and not any(token in line[:850] for token in (
                b'task_started', b'task_complete', b'turn_aborted', b'AgentMessage', b'UserMessage',
                b'"agent_message"', b'"user_message"')):
            continue
        try:
            record = json.loads(line)
        except (ValueError, UnicodeError, RecursionError):
            continue
        if isinstance(record, dict):
            yield record


def codex_pairs(rows, sid, born, ignored_prefixes):
    completed = deque(maxlen=2)
    pending = {}
    active = None
    for obj in rows:
        data = obj.get('payload')
        if obj.get('type') != 'event_msg' or not isinstance(data, dict):
            continue
        if sid and data.get('thread_id') and data['thread_id'] != sid:
            continue
        when = obj.get('timestamp')
        if born and isinstance(when, str) and when < born:
            continue
        kind = data.get('type')
        if not isinstance(kind, str):
            continue
        turn = data.get('turn_id') or active or ''
        if not isinstance(turn, str):
            continue
        if kind == 'task_started':
            active = turn
            pending[turn] = {}
            continue
        if kind in ('turn_aborted', 'task_complete'):
            current = pending.pop(turn, {})
            if active == turn:
                active = None
            if kind == 'task_complete' and current.get('question'):
                final = excerpt(data.get('last_agent_message'), 'assistant', ignored_prefixes) or current.get('answer')
                if final:
                    completed.append(pair(current['question'], final))
            continue
        item = data.get('item') or {}
        if not isinstance(item, dict) or (kind == 'item_completed' and not isinstance(item.get('type'), str)):
            continue
        visible = visible_turn(obj, final_only=True)
        if not visible:
            continue
        role, raw = visible
        text = excerpt(raw, role, ignored_prefixes)
        if role == 'user':
            if text:
                # Several human messages may steer one turn. Pair the last ask with its reply.
                pending[turn] = {'question': text}
        elif text and turn in pending and (item.get('phase') or data.get('phase')) == 'final_answer':
            pending[turn]['answer'] = text
            # Legacy rollouts can lack lifecycle records or turn IDs. Only an explicit final qualifies.
            if active is None and not turn:
                current = pending.pop(turn)
                if current.get('question'):
                    completed.append(pair(current['question'], text))
    return list(completed)


def claude_pairs(rows, sid, ignored_prefixes):
    completed = deque(maxlen=2)
    ancestry = {}
    latest = None
    answered = set()
    for position, obj in enumerate(rows):
        if sid and obj.get('sessionId') and obj['sessionId'] != sid:
            continue
        if obj.get('isSidechain') or obj.get('agentId'):
            continue
        parent = obj.get('parentUuid')
        if (parent is not None and not isinstance(parent, str)) or (
                obj.get('uuid') is not None and not isinstance(obj['uuid'], str)):
            continue
        question = ancestry.get(parent) if parent else latest
        kind = obj.get('type')
        message = obj.get('message')
        if not isinstance(message, dict):
            message = {}
        if (kind in ('user', 'assistant') and kind == message.get('role')
                and not any(obj.get(flag) for flag in ('isMeta', 'isSynthetic', 'isCompactSummary',
                                                        'isVisibleInTranscriptOnly', 'isApiErrorMessage'))):
            content = message.get('content')
            blocks = [{'type': 'text', 'text': content}] if isinstance(content, str) else content
            blocks = [b for b in blocks if isinstance(b, dict)] if isinstance(blocks, list) else []
            types = {b['type'] for b in blocks if isinstance(b.get('type'), str)}
            raw = '\n'.join(b['text'] for b in blocks if b.get('type') == 'text' and isinstance(b.get('text'), str))
            text = excerpt(raw, kind, ignored_prefixes)
            if kind == 'user' and 'tool_result' not in types:
                origin = obj.get('origin') or {}
                origin = origin.get('kind') if isinstance(origin, dict) else None
                human = origin == 'human' or obj.get('turnOrigin') == 'human'
                if origin not in (None, 'human') or (
                        not human and (obj.get('entrypoint') == 'sdk-cli' or obj.get('turnOrigin') == 'sdk')):
                    text = ''
                question = (obj.get('uuid') or position, text) if text else None
                latest = question
            elif (kind == 'assistant' and message.get('stop_reason') in ('end_turn', 'stop_sequence')
                  and text and question and question[0] not in answered):
                completed.append(pair(question[1], text))
                answered.add(question[0])
        if obj.get('uuid'):
            ancestry[obj['uuid']] = question
    return list(completed)


def read_preview(path, harness, ignored_prefixes=()):
    """Return excerpts only. The caller supplies the resolved, selected root transcript path."""
    if not isinstance(harness, str) or not isinstance(path, (str, Path)):
        return unavailable()
    codex = harness.lower() == 'codex'
    if not codex and harness.lower() != 'claude':
        return unavailable()
    path = Path(path)
    compressed = path.suffix == '.zst'
    if compressed and zstd is None:
        return unavailable()
    if not codex and ('subagents' in path.parts or path.name.startswith('agent-')):
        return unavailable()
    try:
        with (zstd.open(path, 'rb') if compressed else path.open('rb')) as stream:
            sid = born = ''
            if codex:
                first = stream.readline()
                if not first:
                    return unavailable()
                meta = json.loads(first)
                if not isinstance(meta, dict):
                    return unavailable()
                if meta.get('type') == 'session_meta':
                    details = meta.get('payload')
                    if not isinstance(details, dict):
                        return unavailable()
                    source = details.get('source')
                    if (details.get('thread_source') not in (None, 'user') or details.get('parent_thread_id')
                            or (isinstance(source, dict) and 'subagent' in source)):
                        return unavailable()
                    sid = details.get('id') or ''
                    born = details.get('timestamp') or ''
                    if not isinstance(sid, str) or not isinstance(born, str):
                        return unavailable()
                    match = _THREAD.search(path.name)
                    if sid and match and sid != match[0]:
                        return unavailable()
                else:
                    stream.seek(0)
            else:
                match = _THREAD.fullmatch(path.name.removesuffix('.zst').removesuffix('.jsonl'))
                sid = match[0] if match else ''
            first_offset = stream.tell()
            size = path.stat().st_size
            window = size if compressed else 512 * 1024
            while True:
                start = first_offset if compressed else max(first_offset, size - window)
                if stream.tell() != start:
                    stream.seek(start)
                if start > first_offset:
                    stream.readline()  # Discard the partial first record at the edge of the window.
                rows = records(stream, codex)
                pairs = codex_pairs(rows, sid, born, ignored_prefixes) if codex else claude_pairs(rows, sid, ignored_prefixes)
                if len(pairs) == 2 or start == first_offset:
                    break
                window *= 4
        messages = [message for exchange in pairs for message in exchange]
        return {'state': 'available', 'messages': messages} if messages else unavailable()
    except _ERRORS:
        return unavailable()
