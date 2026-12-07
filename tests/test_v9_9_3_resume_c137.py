import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'scripts'))
from v9_9_3_resume_c137 import (CHECKS, SNAPSHOT, sha, verify_closed, LINT_FILE,
    LINT_BEFORE, LINT_AFTER, historical_snapshot_with_lint_reversed)


class ResumeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.stage = self.root / 'stage'
        self.logs = self.stage / 'logs'
        self.logs.mkdir(parents=True)
        self.rules = {n: ['cargo', n] for n in CHECKS}
        self.records = {}
        for n in CHECKS:
            path = self.logs / f'engineering-{n}.log'
            code = 101 if n == 'clippy' else 0
            path.write_text(f'$ cargo {n}\nexit_code={code}\nsource_snapshot_sha256={SNAPSHOT}\n\nfixture\n', encoding='utf8')
            self.records[n] = dict(command=self.rules[n], exit_code=code, log=dict(path=path.relative_to(self.root).as_posix(), sha256=sha(path)))
        self.persist()

    def persist(self):
        regression = self.stage / 'regression.json'
        regression.write_text(json.dumps(dict(provenance={'fixture': True}, engineering_checks=self.records)), encoding='utf8')
        (self.stage / 'baseline.json').write_text(json.dumps(dict(source_snapshot={'sha256': SNAPSHOT}, artifacts={'fixture': True}, inventory={'regression.json': sha(regression)})), encoding='utf8')

    def verify(self):
        return verify_closed(self.stage, self.logs, SNAPSHOT, self.rules, self.root)

    def test_closed_failure_is_preserved(self):
        self.assertEqual(self.verify()['clippy'], 101)

    def test_missing_regression_blocks_resume(self):
        (self.logs / 'engineering-regression.log').unlink()
        with self.assertRaisesRegex(RuntimeError, 'incomplete'):
            self.verify()

    def test_tampered_log_rejected(self):
        (self.logs / 'engineering-tests.log').write_text('tampered', encoding='utf8')
        with self.assertRaisesRegex(RuntimeError, 'log hash'):
            self.verify()

    def test_rehashed_false_exit_rejected(self):
        self.records['clippy']['exit_code'] = 0
        self.persist()
        with self.assertRaisesRegex(RuntimeError, 'log header'):
            self.verify()

    def test_unrepinned_envelope_rejected(self):
        (self.stage / 'regression.json').write_text('{}', encoding='utf8')
        with self.assertRaisesRegex(RuntimeError, 'not closed'):
            self.verify()

    def test_only_known_lint_edit_can_reconstruct_old_source(self):
        import hashlib
        (self.root / 'Cargo.toml').write_bytes(b'fixture manifest\n')
        (self.root / 'Cargo.lock').write_bytes(b'fixture lock\n')
        lint = self.root / LINT_FILE
        lint.parent.mkdir(parents=True)
        old = b'prefix\n' + LINT_BEFORE + b'\nbody\n'
        new = old.replace(LINT_BEFORE, LINT_AFTER)
        lint.write_bytes(new)
        h = hashlib.sha256()
        for rel, data in [('Cargo.toml', b'fixture manifest\n'), ('Cargo.lock', b'fixture lock\n'), (LINT_FILE, old)]:
            h.update(rel.encode() + b'\0' + data + b'\0')
        expected = h.hexdigest()
        self.assertEqual(historical_snapshot_with_lint_reversed(self.root), expected)
        self.assertEqual(lint.read_bytes(), new)
        lint.write_bytes(new + b'unrelated change')
        self.assertNotEqual(historical_snapshot_with_lint_reversed(self.root), expected)
        lint.write_bytes(new + LINT_AFTER)
        with self.assertRaisesRegex(RuntimeError, 'unexpected CCTV'):
            historical_snapshot_with_lint_reversed(self.root)


if __name__ == '__main__':
    unittest.main()
