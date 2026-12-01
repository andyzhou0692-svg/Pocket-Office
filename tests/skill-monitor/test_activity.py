import json
from datetime import datetime, timezone
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'scripts/skill-monitor'))
from activity import Activity


class ActivityTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.cx = self.root / 'codex'
        self.cl = self.root / 'claude'
        self.sid = '01000000-0000-0000-0000-000000000001'
        self.worker = '01000000-0000-0000-0000-000000000002'
        self.repo = self.root / 'work'
        self.path = self.repo / 'skills/formatting/SKILL.md'
        self.path.parent.mkdir(parents=True)
        self.path.write_text('---\nname: formatting\n---\n')
        self.skills = [dict(id='formatting', name='formatting', paths=[str(self.path)]),
                       dict(id='boot', name='getting-started', paths=[],
                            invocationNames={'Claude': ['samples:getting-started']})]
        self.cl.mkdir()
        self.log = self.cx / 'sessions' / ('rollout-' + self.sid + '.jsonl')
        self.log.parent.mkdir(parents=True)
        self.now = time.time() - 80
        self.since = self.now - 10
        self.a = Activity(self.cx, self.cl)
        self.append(self.log, self.meta(self.sid, 0))

    def stamp(self, seconds):
        return datetime.fromtimestamp(self.now + seconds, timezone.utc).isoformat().replace('+00:00', 'Z')

    def meta(self, sid, seconds, **fields):
        return dict(type='session_meta', timestamp=self.stamp(seconds), payload=dict(
            id=sid, timestamp=self.stamp(seconds), cwd=str(self.repo), **fields))

    def append(self, path, record):
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open('a') as file:
            file.write(json.dumps(record) + '\n')

    def command(self, key, seconds, command, output, exit_code=0, sid=None):
        return dict(type='event_msg', timestamp=self.stamp(seconds), payload=dict(
            type='item_completed', thread_id=sid or self.sid, item=dict(
                id=key, type='CommandExecution', cwd=str(self.repo), command=['zsh', '-lc', command],
                exit_code=exit_code, aggregated_output=output)))

    def snap(self):
        return self.a.snapshot(self.skills, self.since)

    def test_codex_reads_filter_attempts_catalogs_and_quoted_commands(self):
        self.append(self.log, self.command('ok', 2, 'cat skills/formatting/SKILL.md', 'formatting body'))
        self.append(self.log, self.command('missing', 3, 'cat skills/formatting/SKILL.md', 'permission denied', 1))
        self.append(self.log, self.command('listing', 4, 'ls skills/formatting/SKILL.md', str(self.path)))
        self.append(self.log, self.command('sample', 5, "python - <<'PY'\ncat skills/formatting/SKILL.md\nPY", 'sample'))
        self.append(self.log, self.command('index', 6, 'cat skills/formatting/SKILL.md | grep name', 'name: formatting'))
        self.append(self.log, self.command('example', 7, 'echo "cat skills/formatting/SKILL.md"', 'cat skills/formatting/SKILL.md'))
        self.append(self.log, self.command('redirect', 8, 'cat skills/formatting/SKILL.md >/dev/null', ''))
        self.assertEqual([e['skill'] for e in self.snap()['events']], ['formatting'])

    def test_child_parent_title_worker_and_duplicates(self):
        index = self.cx / 'session_index.jsonl'
        self.append(index, dict(id=self.sid, thread_name='Model review'))
        event = self.command('root-call', 1, 'cat skills/formatting/SKILL.md', 'skill body')
        self.append(self.log, event)
        child = self.log.with_name('rollout-' + self.worker + '.jsonl')
        self.append(child, self.meta(self.worker, 3, parent_thread_id=self.sid, source={'subagent': {
            'thread_spawn': {'parent_thread_id': self.sid, 'agent_path': '/root/accounting'}}}))
        self.append(child, event)
        self.append(child, self.command('new', 4, 'cat skills/formatting/SKILL.md', 'skill body', sid=self.worker))
        events = self.snap()['events']
        self.assertEqual([(r['chatId'], r['chat'], r['agent']) for r in events], [
            (self.sid, 'Model review', '/root/accounting'), (self.sid, 'Model review', 'Main agent')])

    def test_chat_preview_lookup_uses_parent_and_qualifies_the_harness(self):
        claude_root = self.cl / 'project' / (self.sid + '.jsonl')
        claude_worker = self.cl / 'project' / self.sid / 'subagents' / 'agent-test.jsonl'
        for path in (claude_root, claude_worker):
            self.append(path, dict(type='user', sessionId=self.sid, message={'content': 'hello'}))
        self.snap()
        self.assertEqual(self.a.transcripts['Claude', self.sid], claude_root)
        self.assertEqual(self.a.transcripts['Codex', self.sid], self.log)

    def test_claude_confirmed_load_result_and_bootstrap(self):
        transcript = self.cl / 'project' / (self.sid + '.jsonl')
        def record(kind, item, seconds, **kwargs):
            self.append(transcript, dict(type=kind, sessionId=self.sid, timestamp=self.stamp(seconds),
                                         message={'content': [item]}, **kwargs))
        for key in ('a', 'b'):
            record('assistant', dict(type='tool_use', id=key, name='Skill', input={'skill': 'formatting'}), 1)
        wrapper = dict(type='tool_result', content='receipt')
        record('user', dict(wrapper, tool_use_id='a', is_error=False), 2)
        record('user', dict(wrapper, tool_use_id='b', is_error=True), 3)
        record('attachment', {}, 4, attachment={'type': 'hook_additional_context', 'hookEvent': 'SessionStart',
               'content': ["Below is the full content of your 'samples:getting-started' skill"]})
        record('attachment', {}, 5, attachment={'type': 'hook_success', 'hookEvent': 'Stop',
               'command': 'python3 /local/private/report.py', 'exitCode': 0})
        snapshot = self.snap()
        self.assertEqual([(e['kind'], e['skill']) for e in snapshot['events']], [('automatic', 'boot'), ('invoke', 'formatting')])
        self.assertEqual([(h['name'], h['status']) for h in snapshot['hooks']], [('report.py', 'Succeeded')])
        self.assertNotIn('/local/private', json.dumps(snapshot))

    def test_nested_command_receipt_and_wrapper_count_once(self):
        def item(seconds, **payload):
            self.append(self.log, dict(type='response_item', timestamp=self.stamp(seconds), payload=payload))
        code = "await tools.exec_command({cmd:'cat skills/formatting/SKILL.md'})"
        item(1, type='custom_tool_call', name='exec', input=code, call_id='outer')
        self.append(self.log, self.command('nested', 2, 'cat skills/formatting/SKILL.md', '---\nname: formatting\n---'))
        item(3, type='custom_tool_call_output', output='Output:\n---\nname: formatting\n---', call_id='outer')
        self.assertEqual(len(self.snap()['events']), 1)
        item(4, type='custom_tool_call', name='exec', input=code, call_id='older-wrapper')
        item(5, type='custom_tool_call_output', output='Output:\n---\nname: formatting\n---', call_id='older-wrapper')
        self.assertEqual(len(self.snap()['events']), 2)

    def test_incremental_refresh_partial_record_and_earlier_period(self):
        self.append(self.log, self.command('old', 1, 'cat skills/formatting/SKILL.md', 'body'))
        self.since = self.now + 2
        self.assertEqual(self.snap()['events'], [])
        with patch('activity.scan', side_effect=AssertionError('reread unchanged file')):
            self.assertEqual(self.snap()['events'], [])
        data = json.dumps(self.command('new', 4, 'cat skills/formatting/SKILL.md', 'body'))
        with self.log.open('a') as f:
            f.write(data[:80])
        self.assertEqual(self.snap()['events'], [])
        with self.log.open('a') as f:
            f.write(data[80:] + '\n')
        self.assertEqual(len(self.snap()['events']), 1)
        self.since = self.now - 2
        self.assertEqual(len(self.snap()['events']), 2)

    def test_only_developer_hook_signatures_with_matching_identity(self):
        for index, role, chat in [(1, 'user', self.sid), (2, 'assistant', self.sid),
                                  (3, 'developer', self.worker), (4, 'developer', self.sid)]:
            self.append(self.log, dict(type='response_item', timestamp=self.stamp(index), payload=dict(
                type='message', role=role, content=[{'type': 'input_text', 'text': 'Fixture hook on thread ' + chat}])))
        self.assertEqual(self.snap()['hooks'], [])
        markers = [('UserPromptSubmit', 'sample_hook.py', 'Fixture hook on thread {session_id}', 'exact')]
        matched = self.a.snapshot(self.skills, self.since, markers)
        self.assertEqual([(h['name'], h['status']) for h in matched['hooks']],
                         [('sample_hook.py', 'Output observed')])
        self.assertEqual(self.snap()['hooks'], [])

    def test_standalone_guide_and_old_plugin_version_match_exact_sources(self):
        old_version = self.root / '.codex/plugins/cache/market/books/1.2.0/skills/review/SKILL.md'
        current = self.root / '.codex/plugins/cache/market/books/1.3.0/skills/review/SKILL.md'
        guide = self.root / 'vault/skills/field-guide.md'
        self.skills += [dict(id='review', name='Review', paths=[str(current)]),
                        dict(id='guide', name='Field guide', paths=[str(guide)])]
        self.append(self.log, self.command('guide', 1, f'cat "{guide}"', 'guide text'))
        self.append(self.log, self.command('old-version', 2, f'cat "{old_version}"', 'old plugin text'))
        self.append(self.log, self.command('other', 3, f'cat "{self.repo}/other/field-guide.md"', 'unrelated'))
        self.assertEqual([e['skill'] for e in self.snap()['events']], ['review', 'guide'])

    def test_claude_slash_needs_loaded_body_and_uses_exact_alias(self):
        self.skills.append(dict(id='other', name='formatting', paths=[], invocationNames={'Claude': ['plugin:formatting']}))
        self.skills[0]['invocationNames'] = {'Claude': ['formatting']}
        transcript = self.cl / 'project' / (self.sid + '.jsonl')
        def user(seconds, text, is_meta=False):
            self.append(transcript, dict(type='user', sessionId=self.sid, timestamp=self.stamp(seconds),
                                         isMeta=is_meta, message={'content': text}))
        user(1, '<command-name>/formatting</command-name>')
        self.assertEqual(self.snap()['events'], [])
        user(2, 'Base directory for this skill: ' + str(self.path.parent) + '\n\nSkill text', True)
        user(3, 'Possible <command-name>/plugin:formatting</command-name>')
        self.assertEqual([e['skill'] for e in self.snap()['events']], ['formatting'])

    def test_linked_worktree_identity_replacement_and_unrelated_repo(self):
        import subprocess

        def git(root, *args):
            subprocess.run(['git', '-C', str(root), *args], check=True, capture_output=True)

        source = self.root / 'project'
        source.mkdir()
        relative = Path('.claude/skills/formatting/SKILL.md')
        canonical = source / relative
        canonical.parent.mkdir(parents=True)
        canonical.write_text('---\nname: formatting\n---\n')
        (source / '.agents/skills').mkdir(parents=True)
        (source / '.agents/skills/formatting').symlink_to('../../.claude/skills/formatting')
        git(source, 'init')
        git(source, 'add', '.')
        git(source, '-c', 'user.email=local@example.com', '-c', 'user.name=Fixture',
            'commit', '-m', 'Skills')
        linked = self.root / 'linked'
        git(source, 'worktree', 'add', '--detach', str(linked))
        unrelated = self.root / 'other-repo'
        git(source, 'clone', '--local', str(source), str(unrelated))
        self.skills[0]['paths'] = [str(canonical), str(source / '.agents/skills/formatting/SKILL.md')]
        for index, path in enumerate([linked / relative, linked / '.agents/skills/formatting/SKILL.md', unrelated / relative]):
            self.append(self.log, self.command(str(index), 3 + index, f'cat "{path}"', 'skill body'))
        self.assertEqual([e['skill'] for e in self.snap()['events']], ['formatting', 'formatting'])
        # The same path in an old checkout may name a different, retired skill.
        (linked / relative).write_text('---\nname: retired-guide\n---\n')
        self.a = Activity(self.cx, self.cl)
        self.assertEqual(self.snap()['events'], [])

    def test_brace_expansion_only_attributes_bodies_returned_and_current_paths(self):
        proof = self.repo / 'skills/proof/SKILL.md'
        self.skills.extend([dict(id='proof', name='proof', paths=[str(proof)]),
                            dict(id='replacement', name='retired', paths=[str(self.root / 'plugins/retired/SKILL.md')])])
        self.append(self.log, self.command('both', 2, 'cat skills/{formatting,proof,retired}/SKILL.md',
                                          '---\nname: formatting\n---\n---\nname: proof\n---\n---\nname: retired\n---'))
        self.append(self.log, self.command('partial', 3, 'cat skills/{formatting,proof}/SKILL.md',
                                          '---\nname: formatting\n---'))
        self.assertCountEqual([e['skill'] for e in self.snap()['events']], ['formatting', 'proof', 'formatting'])
