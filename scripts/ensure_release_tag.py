"""Ensure the release tag resolves to the audited SHA, without broader credentials."""
import json
import os
import re
import urllib.error
import urllib.parse
import urllib.request


class ApiError(RuntimeError):
    def __init__(self, status):
        self.status = status
        super().__init__(f'GitHub API returned HTTP {status}')


def checked_sha(value):
    if not isinstance(value, str) or not re.fullmatch(r'[0-9a-f]{40}', value):
        raise ValueError('invalid GitHub commit/object SHA')
    return value


def ensure_tag(api, *, tag, sha, automatic):
    checked_sha(sha)
    if not isinstance(tag, str) or not re.fullmatch(r'v[A-Za-z0-9][A-Za-z0-9._+-]{0,159}', tag):
        raise ValueError('invalid release tag')
    path = 'git/ref/tags/' + urllib.parse.quote(tag, safe='')

    def resolve():
        try:
            ref = api('GET', path)
        except ApiError as exc:
            if exc.status == 404:
                return None
            raise
        if ref['ref'] != 'refs/tags/' + tag:
            raise ValueError('unexpected tag reference')
        obj = ref['object']
        for _ in range(8):
            object_sha = checked_sha(obj['sha'])
            if obj['type'] == 'commit':
                return object_sha
            if obj['type'] != 'tag':
                raise ValueError('release tag does not resolve to a commit')
            obj = api('GET', 'git/tags/' + object_sha)['object']
        raise ValueError('release tag resolution depth exceeded')

    def verify_existing():
        existing = resolve()
        if existing is not None and existing != sha:
            raise ValueError('release tag points to a different commit')
        return existing is not None

    def superseded():
        if not automatic:
            return False
        ref = api('GET', 'git/ref/heads/main')
        if ref['ref'] != 'refs/heads/main' or ref['object']['type'] != 'commit':
            raise ValueError('invalid main ref')
        return checked_sha(ref['object']['sha']) != sha

    exists = verify_existing()
    if superseded():
        return 'superseded'
    if exists:
        return 'publish'
    try:
        api('POST', 'git/refs', {'ref': 'refs/tags/' + tag, 'sha': sha})
    except ApiError as exc:
        if exc.status not in (403, 422):
            raise
        exists = verify_existing()
        if superseded():
            return 'superseded'
        if not exists:
            raise
    if not verify_existing():
        raise ValueError('release tag missing after creation')
    return 'superseded' if superseded() else 'publish'


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def github_api(repository, token):
    if not re.fullmatch(r'[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+', repository) or not token:
        raise ValueError('invalid repository or missing token')
    opener = urllib.request.build_opener(NoRedirect())

    def request(method, path, body=None):
        req = urllib.request.Request('https://api.github.com/repos/' + repository + '/' + path,
            data=None if body is None else json.dumps(body).encode('utf8'), method=method,
            headers={'Authorization': 'Bearer ' + token, 'Accept': 'application/vnd.github+json',
                     'Content-Type': 'application/json', 'X-GitHub-Api-Version': '2022-11-28',
                     'User-Agent': 'ALR-release-pipeline'})
        try:
            with opener.open(req, timeout=30) as response:
                raw = response.read(1024*1024+1)
        except urllib.error.HTTPError as exc:
            raise ApiError(exc.code) from None
        if len(raw) > 1024*1024:
            raise ValueError('oversized GitHub response')
        return json.loads(raw)
    return request


def is_automatic_prerelease(env):
    return (env['GITHUB_EVENT_NAME'] == 'push' and env['GITHUB_REF'] == 'refs/heads/main'
            and env['PRERELEASE'] == 'true'
            and env['TAG'].endswith('-dev.' + env['GITHUB_RUN_NUMBER'] + '.' + env['GITHUB_SHA'][:7]))


def main():
    env = os.environ
    tag, sha = env['TAG'], env['GITHUB_SHA']
    automatic = is_automatic_prerelease(env)
    status = ensure_tag(github_api(env['GITHUB_REPOSITORY'], env['GH_TOKEN']),
                        tag=tag, sha=sha, automatic=automatic)
    with open(env['GITHUB_OUTPUT'], 'a', encoding='utf8') as stream:
        stream.write('publish=' + ('true' if status == 'publish' else 'false') + '\n')
    if status == 'superseded':
        with open(env['GITHUB_STEP_SUMMARY'], 'a', encoding='utf8') as stream:
            stream.write('### Automatic prerelease superseded\n\n'
                         f'`{tag}` was not published because `main` no longer points to `{sha}`. '
                         'The verified artifacts remain attached to this workflow run. '
                         'No tag was moved and no permission was broadened.\n')
    print('Release tag decision: ' + status)


if __name__ == '__main__':
    main()
