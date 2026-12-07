import unittest
from unittest.mock import Mock

from ensure_release_tag import ApiError, ensure_tag, is_automatic_prerelease


SHA = 'a' * 40
NEW = 'b' * 40
TAG = 'v0.1.0-dev.1.aaaaaaa'
TAG_PATH = 'git/ref/tags/' + TAG
MAIN_PATH = 'git/ref/heads/main'


def ref(name, sha=SHA, kind='commit'):
    return {'ref': name, 'object': {'sha': sha, 'type': kind}}


class ReleaseTagTests(unittest.TestCase):
    def test_only_automatic_main_prerelease_can_be_superseded(self):
        env = dict(GITHUB_EVENT_NAME='push', GITHUB_REF='refs/heads/main', PRERELEASE='true',
                   TAG=TAG, GITHUB_RUN_NUMBER='1', GITHUB_SHA=SHA)
        self.assertTrue(is_automatic_prerelease(env))
        for change in (dict(GITHUB_EVENT_NAME='workflow_dispatch'),dict(GITHUB_REF='refs/tags/v1'),
                       dict(PRERELEASE='false'),dict(TAG='v1.2.3'),dict(GITHUB_RUN_NUMBER='2')):
            self.assertFalse(is_automatic_prerelease(dict(env,**change)))

    def test_head_advances_after_successful_creation(self):
        result,_=self.run_case([ApiError(404),ref('refs/heads/main'),{},
                               ref('refs/tags/'+TAG),ref('refs/heads/main',NEW)])
        self.assertEqual(result,'superseded')

    def run_case(self, responses, automatic=True):
        api = Mock(side_effect=responses)
        result = ensure_tag(api, tag=TAG, sha=SHA, automatic=automatic)
        return result, api

    def test_current_head_creates_and_verifies_exact_tag(self):
        result, api = self.run_case([ApiError(404), ref('refs/heads/main'), {},
                                     ref('refs/tags/'+TAG), ref('refs/heads/main')])
        self.assertEqual(result, 'publish')
        api.assert_any_call('POST', 'git/refs', {'ref':'refs/tags/'+TAG,'sha':SHA})

    def test_superseded_automatic_does_not_create_tag(self):
        result, api = self.run_case([ApiError(404), ref('refs/heads/main', NEW)])
        self.assertEqual(result, 'superseded')
        self.assertEqual(api.call_count, 2)

    def test_permission_failure_at_head_is_fatal(self):
        for status in (403, 422):
            with self.subTest(status=status), self.assertRaises(ApiError):
                self.run_case([ApiError(404),ref('refs/heads/main'),ApiError(status),
                               ApiError(404),ref('refs/heads/main')])

    def test_head_advances_during_creation(self):
        result, api = self.run_case([ApiError(404),ref('refs/heads/main'),ApiError(403),
                                     ApiError(404),ref('refs/heads/main', NEW)])
        self.assertEqual(result, 'superseded')
        self.assertEqual(api.call_count,5)

    def test_explicit_release_does_not_skip(self):
        with self.assertRaises(ApiError):
            self.run_case([ApiError(404),ApiError(403),ApiError(404)],automatic=False)
        result,api=self.run_case([ref('refs/tags/'+TAG)],automatic=False)
        self.assertEqual(result,'publish')
        self.assertEqual(api.call_count,1)

    def test_conflicting_tag_fails_even_on_superseded_run(self):
        with self.assertRaisesRegex(ValueError,'different commit'):
            self.run_case([ref('refs/tags/'+TAG, NEW),ref('refs/heads/main',NEW)])

    def test_existing_annotated_tag(self):
        result,api=self.run_case([ref('refs/tags/'+TAG, NEW, 'tag'),
                                  {'object':{'type':'commit','sha':SHA}}],automatic=False)
        self.assertEqual(result,'publish')
        api.assert_any_call('GET','git/tags/'+NEW)

    def test_non_404_lookup_errors_fail_closed(self):
        for status in (401,403,429,500):
            with self.subTest(status=status),self.assertRaises(ApiError):
                self.run_case([ApiError(status)])

    def test_concurrent_exact_creation_is_idempotent(self):
        result,_=self.run_case([ApiError(404),ref('refs/heads/main'),ApiError(422),
            ref('refs/tags/'+TAG),ref('refs/heads/main'),ref('refs/tags/'+TAG),ref('refs/heads/main')])
        self.assertEqual(result,'publish')

    def test_created_tag_wrong_or_missing_is_fatal(self):
        for response in (ref('refs/tags/'+TAG,NEW), ApiError(404)):
            with self.assertRaises(ValueError):
                self.run_case([ApiError(404),ref('refs/heads/main'),{},response])


if __name__=='__main__':
    unittest.main()
