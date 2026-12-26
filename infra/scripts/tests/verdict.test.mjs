import { test } from 'node:test';
import assert from 'node:assert/strict';
import { explain, failures as read, judge, markdown } from '../verdict.mjs';
import { trackComment, trackIssue } from '../github.mjs';

const job = (name, conclusion, step) => ({ id: 1, name, status: 'completed', conclusion, html_url: 'https://example.invalid/1',
  steps: step ? [{ name: 'Checkout', conclusion: 'success' }, { name: step, conclusion: 'failure' }] : [] });
const failures = log => read(log).names;
const stamp = text => text.split('\n').map(line => `2026-12-25T09:44:55.1234567Z ${line}`).join('\n');

test('a change works when every check passed or was not needed', () => {
  const verdict = judge([job('CI / Rust Tests', 'success'), job('E2E', 'skipped')], { ci: { result: 'success' }, e2e: { result: 'skipped' } });
  assert.equal(verdict.state, 'works');
  assert.match(markdown(verdict, 'This change'), /✅ This change works[\s\S]*Passed: session server\./);
});
test('a failing test breaks the change and is named', () => {
  const verdict = judge([job('E2E / End-to-End (newest Jellyfin, part 1)', 'failure', 'Run the end-to-end suite'), job('CI / Rust Tests', 'success')]);
  assert.equal(verdict.state, 'broken');
  verdict.problems[0].names = ['the `host` leaves'];
  const text = markdown(verdict, 'This change');
  assert.match(text, /❌ This change does not work/);
  assert.match(text, /\*\*Watching together on the newest Jellyfin\.\*\*/);
  assert.match(text, /- `the 'host' leaves`/);
});
test('a runner or network failure is not blamed on the change', () => {
  for (const problem of [job('CI / .NET Tests', 'failure', 'Setup .NET'), job('CI / .NET Tests', 'failure'), job('CI / .NET Tests', 'cancelled')]) {
    const verdict = judge([problem]);
    assert.equal(verdict.state, 'unknown');
    assert.match(markdown(verdict, 'This change'), /could not be checked/);
  }
});
test('a check that hangs breaks the change', () => {
  assert.equal(judge([job('E2E / End-to-End (oldest Jellyfin, part 2)', 'timed_out')]).state, 'broken');
});
test('a check that never started does not count as passed', () => {
  assert.equal(judge([], { e2e: { result: 'failure' } }).state, 'unknown');
});

test('names the failing Playwright tests but not the ones that passed on retry', () => {
  assert.deepEqual(failures(stamp(`  1) tests/a.spec.js:6:1 › the host leaves ───
  1 failed
    tests/a.spec.js:6:1 › the host leaves ─
  1 flaky
    tests/b.spec.js:9:1 › the guest waits
  59 passed (14.5m)
error: recipe \`e2e\` failed on line 112 with exit code 1
##[error]Process completed with exit code 1.
npm cache cleanup`)), ['the host leaves']);
});
test('names failing Rust tests and compiler errors', () => {
  assert.deepEqual(failures(stamp('test a::ok ... ok\ntest a::b ... FAILED\nerror: test failed, to rerun pass `--bin x`')), ['a::b']);
  assert.deepEqual(failures(stamp('error[E0308]: mismatched types\n   --> src/auth.rs:399:13\nerror: could not compile `x`')),
    ['error[E0308]: mismatched types (src/auth.rs:399:13)']);
});
test('names the failing Node test, not the suite around it', () => {
  assert.deepEqual(failures(stamp("    not ok 1 - closes the list\n      ---\n      failureType: 'testCodeFailure'\nnot ok 4 - saved rooms\n  ---\n  failureType: 'subtestsFailed'")),
    ['closes the list']);
  assert.deepEqual(failures(stamp('▶ saved rooms\n  ✖ closes the list (1.2ms)\n✖ saved rooms (2ms)\n\n✖ failing tests:\n\ntest at a.test.js:1:1\n✖ closes the list (1.2ms)\n  AssertionError')),
    ['closes the list']);
});
test('names failing .NET tests and falls back to the last line', () => {
  assert.deepEqual(failures(stamp('  Failed Owp.Tests.TokenTests.Expires [12 ms]\n  Error Message:')), ['Owp.Tests.TokenTests.Expires']);
  assert.deepEqual(failures(stamp('Traceback\nAssertionError: Fuzz lockfile drifted\n##[error]Process completed with exit code 1.')),
    ['AssertionError: Fuzz lockfile drifted']);
});

test('an interrupted download is not blamed on the change, but a failing test is', () => {
  const judged = () => judge([job('CI / Release Script Tests', 'failure', 'Verify pinned .NET toolchain alignment')]);
  const interrupted = 'docker: Error response from daemon: net/http: TLS handshake timeout\nToolchain verification failed\n##[error]Process completed with exit code 1.';
  assert.equal(explain(judged(), new Map([[1, stamp(interrupted)]])).state, 'unknown');
  assert.equal(explain(judged(), new Map([[1, stamp(`test a::b ... FAILED\n${interrupted}`)]])).state, 'broken');
  assert.equal(explain(judged(), new Map()).state, 'broken');
});

function fakeGitHub(issues) {
  const calls = [];
  return { calls, all: async () => issues, json: async (method, path, body) => { calls.push([method, path, body]); return { number: 9 }; } };
}
const issue = { number: 7, title: 'Broken', body: 'old', user: { login: 'github-actions[bot]' } };

test('keeps one issue: opens, updates, stays quiet and closes', async () => {
  let github = fakeGitHub([]);
  await trackIssue(github, 'Broken', 'text', 'Solved');
  assert.deepEqual(github.calls.map(([method, path]) => `${method} ${path}`), ['POST /issues']);
  github = fakeGitHub([issue]);
  await trackIssue(github, 'Broken', 'new', 'Solved');
  assert.deepEqual(github.calls.map(([method, path]) => `${method} ${path}`), ['PATCH /issues/7', 'POST /issues/7/comments']);
  github = fakeGitHub([issue]);
  await trackIssue(github, 'Broken', 'old\n', 'Solved');
  assert.deepEqual(github.calls, []);
  await trackIssue(github, 'Broken', '', 'Solved');
  assert.deepEqual(github.calls.at(-1), ['PATCH', '/issues/7', { state: 'closed', state_reason: 'completed' }]);
});
test('does not touch an issue or a comment that somebody else wrote', async () => {
  const github = fakeGitHub([{ ...issue, id: 1, body: '<!-- m --> x', user: { login: 'someone' } }]);
  await trackIssue(github, 'Broken', '', 'Solved');
  assert.deepEqual(github.calls, []);
  await trackComment(github, 3, '<!-- m -->', 'text');
  assert.deepEqual(github.calls.map(([method, path]) => `${method} ${path}`), ['POST /issues/3/comments']);
});
test('a change that works only updates a comment that said otherwise', async () => {
  let github = fakeGitHub([]);
  await trackComment(github, 3, '<!-- m -->', 'works', true);
  assert.deepEqual(github.calls, []);
  github = fakeGitHub([{ id: 5, body: '<!-- m -->\nbroken', user: { login: 'github-actions[bot]' } }]);
  await trackComment(github, 3, '<!-- m -->', 'works', true);
  assert.deepEqual(github.calls, [['PATCH', '/issues/comments/5', { body: '<!-- m -->\nworks' }]]);
});
