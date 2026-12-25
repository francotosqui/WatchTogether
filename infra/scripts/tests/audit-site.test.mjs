import { test } from 'node:test';
import assert from 'node:assert/strict';
import { review } from '../audit-site.mjs';

const accepted = new Map([['GHSA-aaaa-aaaa-aaaa', 'parser']]);
const advisory = (id, name) => ({ url: `https://github.com/advisories/${id}`, name, severity: 'high', title: 'flaw' });
const report = (...via) => ({ vulnerabilities: { parser: { via }, consumer: { via: ['parser'] } } });

test('tolerates an accepted advisory and the packages that inherit it', () => {
  const result = review(report(advisory('GHSA-aaaa-aaaa-aaaa', 'parser')), accepted);
  assert.deepEqual(result.rejected, []);
  assert.equal(result.tolerated.length, 1);
  assert.deepEqual(result.stale, []);
});
test('rejects a new advisory in a package that already has an accepted one', () => {
  const { rejected } = review(report(advisory('GHSA-aaaa-aaaa-aaaa', 'parser'), advisory('GHSA-bbbb-bbbb-bbbb', 'parser')), accepted);
  assert.deepEqual(rejected.map(({ id }) => id), ['GHSA-bbbb-bbbb-bbbb']);
});
test('rejects an accepted advisory in another package', () => {
  assert.equal(review(report(advisory('GHSA-aaaa-aaaa-aaaa', 'other')), accepted).rejected.length, 1);
});
test('names the exceptions that are no longer needed', () => {
  assert.deepEqual(review({ vulnerabilities: {} }, accepted).stale, ['GHSA-aaaa-aaaa-aaaa']);
});
test('does not pass when npm could not audit', () => {
  assert.throws(() => review({ message: 'registry unavailable' }, accepted), /registry unavailable/);
});
