import copy
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from v9_9_3_governance_restart_c126 import cases, evaluate, CAPS
from v9_9_3_governance_denial_c125 import BASELINE_MODES


class GovernanceRestartTests(unittest.TestCase):
    def test_inventory(self):
        for epoch, count in ((0, 34), (1, 36)):
            rows = list(cases(epoch))
            self.assertEqual(len(rows), count)
            self.assertEqual(len({r['id'] for r in rows}), count)
            self.assertEqual(sum(r['kind'] == 'inference' for r in rows), 12)
            self.assertEqual(sum(r['role'] == 'old_reader' for r in rows), 2*epoch)

    def test_scope_and_fallback_are_both_required(self):
        case = next(c for c in cases(0) if c['id'] == 'ungranted/isolated/score/mcp')
        value = dict(capability_authorized=False, action_authorized=False, fallback_applied=True,
                     representation_mode=BASELINE_MODES['score'], authorization_reason='no_active_artifact',
                     capability_state=dict(reason='no_active_artifact', authorized=False, artifact_sha256=None,
                                           active_generation=0, domain='ungranted', task_profile='isolated', capability='score'))
        self.assertTrue(evaluate(case, 200, {'result':value}))
        for field, replacement in [('domain','default'), ('task_profile','default'), ('artifact_sha256','hash'), ('active_generation',1), ('authorized',True)]:
            mutated = copy.deepcopy(value)
            mutated['capability_state'][field] = replacement
            self.assertFalse(evaluate(case, 200, {'result':mutated}))

    def test_management_denial_reason_not_just_status(self):
        case = next(c for c in cases(0) if c['id'] == 'approve/reader/mcp')
        self.assertTrue(evaluate(case, 200, {'error':{'code':-32003,'message':'requires promote permission'}}))
        self.assertFalse(evaluate(case, 200, {'error':{'code':-32003,'message':'artifact must be active'}}))
        case = next(c for c in cases(0) if c['id'] == 'approve/promoter/rest')
        self.assertTrue(evaluate(case, 403, {'error':'an artifact must be active before approval'}))
        self.assertFalse(evaluate(case, 403, {'error':'lacks promote permission'}))

    def test_rotated_credential_rejected(self):
        case = next(c for c in cases(1) if c['id'] == 'auth/rotated_key/mcp')
        self.assertTrue(evaluate(case, 401, {'error':'invalid API key'}))
        self.assertFalse(evaluate(case, 403, {'error':'permission'}))
        self.assertFalse(evaluate(case, 401, {'result':{},'error':'denied'}))

    def test_status_detects_persisted_mutations(self):
        case = next(c for c in cases(0) if c['id'] == 'status/rest')
        status = dict(governance_mode='strict', active_generation=0, grants=[], evaluations=[], revocations=[],
                      capabilities={c:dict(authorized=False) for c in CAPS})
        self.assertTrue(evaluate(case, 200, status))
        for field in ('grants','evaluations','revocations'):
            self.assertFalse(evaluate(case, 200, {**status,field:[{}]}))


if __name__ == '__main__':
    unittest.main()
