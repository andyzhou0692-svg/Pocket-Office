from pathlib import Path
import json
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'scripts/skill-monitor'))
from chat_preview import read_preview, zstd


class ChatPreviewTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / 'session.jsonl'

    def save(self, rows):
        self.path.write_bytes(b''.join(json.dumps(row).encode() + b'\n' for row in rows))

    @staticmethod
    def event(kind, turn=None, **fields):
        payload = dict(type=kind, **fields)
        if turn is not None:
            payload['turn_id'] = turn
        return dict(type='event_msg', payload=payload)

    def message(self, role, turn, text, phase=None, **fields):
        kind, block = ('UserMessage', 'text') if role == 'user' else ('AgentMessage', 'Text')
        item = dict(type=kind, content=[dict(type=block, text=text)], phase=phase)
        return self.event('item_completed', turn, item=item, **fields)

    def test_codex_pairs_completed_turns_and_removes_headers(self):
        self.save([dict(type='session_meta', payload={'id': 'root', 'thread_source': 'user'}),
                   self.event('task_started', 'a'),
                   self.message('user', 'a', '# AGENTS.md instructions for /repo'),
                   self.message('user', 'a', 'Where is the directory?'),
                   self.message('assistant', 'a', 'I will check.', 'commentary'),
                   self.message('assistant', 'a', '[preview · inputs: repository]\n*Source: A. · Status: B.*\n\nOpen **Chats**.', 'final_answer'),
                   self.event('task_complete', 'a'),
                   self.message('user', 'b', '# Files mentioned by the user:\n## screenshot: /private/file\n\n## My request:\nCan I return?'),
                   self.message('assistant', 'b', 'Use **`Esc`**.', 'final_answer'),
                   self.event('task_complete', 'b'), self.event('task_started', 'unfinished'),
                   self.message('user', 'unfinished', 'Incomplete!'),
                   self.message('assistant', 'unfinished', 'Interim answer.', 'final_answer'),
                   self.event('turn_aborted', 'unfinished')])
        preview = read_preview(self.path, 'Codex')
        self.assertEqual(preview['state'], 'available')
        self.assertEqual([m['text'] for m in preview['messages']],
                         ['Where is the directory?', 'Open Chats.', 'Can I return?', 'Use Esc.'])

    def test_legacy_root_cli_handles_unattributed_ui_events(self):
        self.save([dict(type='session_meta', payload={'source': 'cli'}),
                   self.event('task_started'), self.event('user_message', message='A real question.'),
                   self.event('agent_message', phase='commentary', message='Still working.'),
                   self.event('agent_message', message='An unclassified legacy status.'),
                   self.event('task_complete', last_agent_message='A final answer.'),
                   self.event('user_message', message='Second question.'),
                   self.event('agent_message', phase='final_answer', message='Second answer.')])
        self.assertEqual([m['text'] for m in read_preview(self.path, 'codex')['messages']],
                         ['A real question.', 'A final answer.', 'Second question.', 'Second answer.'])

    def test_never_pairs_different_ids_or_exposes_raw_codex_stream(self):
        self.save([self.event('task_started', 'a'), self.message('user', 'a', 'One question.'),
                   self.event('task_started', 'b'), self.message('assistant', 'b', 'Another chat.', 'final_answer'),
                   self.message('user', 'b', '<skill>Some instructions</skill>'),
                   dict(type='response_item', payload=dict(type='message', role='assistant', content='Hidden')),
                   self.event('task_complete', 'b', last_agent_message='Another chat.'),
                   self.event('turn_aborted', 'a')])
        self.assertEqual(read_preview(self.path, 'Codex'), {'state': 'unavailable', 'messages': []})

    @staticmethod
    def cl(role, uuid, parent, content, stop=None, **more):
        return dict(type=role, uuid=uuid, parentUuid=parent, message=dict(role=role, content=content, stop_reason=stop), **more)

    def test_claude_uses_actual_parent_and_model_stop(self):
        self.save([self.cl('user', '1', None, 'First ask'),
                   self.cl('assistant', '2', '1', [{'type': 'thinking', 'thinking': 'private'},
                                                   {'type': 'text', 'text': 'Opening files.'}], 'tool_use'),
                   self.cl('user', '3', '2', [{'type': 'tool_result', 'content': 'raw output'}]),
                   self.cl('user', '4', None, 'Second ask'),
                   self.cl('assistant', '5', '3', [{'type': 'text', 'text': 'First reply'}], 'end_turn'),
                   self.cl('assistant', '6', '4', [{'type': 'text', 'text': 'Second reply'}], 'end_turn'),
                   self.cl('user', '7', '6', '<teammate-message>Private system instruction'),
                   self.cl('assistant', '8', '7', 'Unrelated reply', 'end_turn'),
                   self.cl('user', '9', '8', 'SDK prompt', turnOrigin='sdk', entrypoint='sdk-cli'),
                   self.cl('assistant', '10', '9', 'Unrelated SDK reply', 'end_turn')])
        self.assertEqual([m['text'] for m in read_preview(self.path, 'Claude')['messages']],
                         ['First ask', 'First reply', 'Second ask', 'Second reply'])

    def test_non_object_and_invalid_metadata_unavailable(self):
        for row in [None, [], dict(type='session_meta', payload=[]), dict(type='session_meta',payload={'timestamp': []}),
                    dict(type='session_meta', payload={'source': {'subagent': 'review'}})]:
            self.save([row])
            self.assertEqual(read_preview(self.path, 'Codex')['state'], 'unavailable')
        self.path.write_bytes(b'not JSON\n')
        self.assertEqual(read_preview(self.path, 'Codex')['state'], 'unavailable')

    def test_optional_project_notice_excluded_from_preview(self):
        self.save([self.cl('user', 'a', None, 'Project fixture notice'),
                   self.cl('assistant', 'b', 'a', 'Acknowledged.', 'end_turn')])
        self.assertEqual(read_preview(self.path, 'Claude')['state'], 'available')
        self.assertEqual(read_preview(self.path, 'Claude', ('Project fixture',))['state'], 'unavailable')

    @unittest.skipIf(zstd is None, 'zstd is unavailable')
    def test_compressed_preview_and_word_boundary(self):
        question = 'Question with lots of original words. ' * 24
        self.save([self.cl('user', 'a', None, question), self.cl('assistant', 'b', 'a', 'Actual answer.', 'end_turn')])
        compressed = self.path.with_suffix('.jsonl.zst')
        compressed.write_bytes(zstd.compress(self.path.read_bytes()))
        result = read_preview(compressed, 'Claude')['messages']
        self.assertLessEqual(len(result[0]['text']), 340)
        self.assertTrue(result[0]['text'].endswith('…'))
        self.assertTrue(question.startswith(result[0]['text'][:-1]))
