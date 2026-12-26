import { test } from 'node:test';
import assert from 'node:assert/strict';
import { markdown, parse, parseImage, review } from '../advisories.mjs';

const vulnerability = (id, extra = {}) => ({ id, summary: 'flaw', ...extra });
const report = (path, name, ...vulnerabilities) => ({ results: [{ source: { path: `/locks/${path}` }, packages: [
  { package: { name, version: '1.0.0' }, vulnerabilities, groups: vulnerabilities.map(({ id, aliases = [] }) => ({ ids: [id], aliases })) },
] }] });
const locks = (...args) => parse(report(...args), '/locks/');
const ids = entries => entries.map(({ id }) => id);

test('blocks only the advisories that the change adds', () => {
  const base = locks('src/server/Cargo.lock', 'warp', vulnerability('GHSA-old'));
  const head = locks('src/server/Cargo.lock', 'warp', vulnerability('GHSA-old'), vulnerability('GHSA-new'));
  const { added, known } = review(head, base);
  assert.deepEqual(ids(added), ['GHSA-new']);
  assert.deepEqual(ids(known), ['GHSA-old']);
});
test('another version of a package with the same flaw is not new', () => {
  const head = locks('a/Cargo.lock', 'warp', vulnerability('GHSA-old')).map(entry => ({ ...entry, version: '2.0.0' }));
  assert.deepEqual(review(head, locks('a/Cargo.lock', 'warp', vulnerability('GHSA-old'))).added, []);
});
test('an accepted advisory is tolerated only where it was accepted', () => {
  const accepted = new Map([['docs/package-lock.json parser GHSA-ok', true]]);
  assert.deepEqual(review(locks('docs/package-lock.json', 'parser', vulnerability('GHSA-ok')), [], accepted).added, []);
  assert.equal(review(locks('e2e/package-lock.json', 'parser', vulnerability('GHSA-ok')), [], accepted).added.length, 1);
  assert.deepEqual(review([], [], accepted).stale, ['docs/package-lock.json parser GHSA-ok']);
});
test('an unmaintained crate is a notice, not a vulnerability', () => {
  const head = locks('a/Cargo.lock', 'chrono', vulnerability('RUSTSEC-1', { affected: [{ database_specific: { informational: 'unmaintained' } }] }));
  assert.equal(head[0].notice, 'unmaintained');
  assert.deepEqual(review(head).added, []);
});
test('compares the server image with the published one', () => {
  const image = (...found) => parseImage({ Results: [{ Vulnerabilities: found.map(id => ({ VulnerabilityID: id, PkgName: 'curl', InstalledVersion: '8' })) }, {}] });
  assert.deepEqual(ids(review(image('CVE-1', 'CVE-2'), image('CVE-1')).added), ['CVE-2']);
});
test('the report is empty when there is nothing to do', () => {
  assert.equal(markdown([], ['stale']), '');
  assert.match(markdown(locks('a/Cargo.lock', 'warp', vulnerability('GHSA-a')), []), /`warp` 1\.0\.0 \| `a\/Cargo\.lock` \| flaw \(\[GHSA-a\]/);
});
test('a scan that gave no report does not pass', () => {
  assert.throws(() => parse({ error: 'offline' }), /no report/);
  assert.throws(() => parseImage({}), /no report/);
});
