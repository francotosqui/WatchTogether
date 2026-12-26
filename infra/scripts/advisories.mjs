#!/usr/bin/env node
// Known vulnerabilities in the locked dependencies and in the server image.
//
//   advisories.mjs --base COMMIT
//       Fail only for advisories this checkout has and COMMIT does not: a flaw
//       published today in an old dependency does not block an unrelated change.
//   advisories.mjs --images CANDIDATE.json PUBLISHED.json
//       The same for the server image, from two Trivy JSON reports.
//   advisories.mjs --report FILE [--image PUBLISHED.json]
//       Write every advisory to FILE as Markdown, or leave it empty.
//
// Needs Node 20+, git and Docker.
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const SCANNER = 'ghcr.io/google/osv-scanner:v2.8.1@sha256:d643fe87a1690564aad3675d994a2b602b03ac8284f54ee832b2222d0c0c2612';
const ROOT = fileURLToPath(new URL('../../', import.meta.url));
const SITE = 'docs/package-lock.json';

// Each one is a denial of service or a selector injection that needs hostile
// HTML, CSS or feeds. The site parses only its own pages and styles, while it
// builds, and publishes static files: none of this code reaches a visitor or a
// WatchTogether installation. The patched versions do not fit the ranges that
// Astro (through svgo) and cheerio accept. Remove an entry once they do; the
// report names the ones that are no longer needed.
export const ACCEPTED = new Map([
  ['GHSA-wp8c-jm64-5g84', 'parse5'],
  ['GHSA-42h4-gpjh-8xhf', 'domutils'],
  ['GHSA-qx47-vpjg-465w', 'domutils'],
  ['GHSA-f3vc-4w2g-4762', 'domutils'],
  ['GHSA-5pwf-qwq7-cwxj', 'domutils'],
  ['GHSA-pvqx-4ghw-x6gp', 'domutils'],
  ['GHSA-67qx-9g9r-35qr', 'domutils'],
  ['GHSA-4x64-245j-54h4', 'css-what'],
  ['GHSA-2xp8-p559-r942', 'css-what'],
  ['GHSA-9j36-46c5-8qff', 'css-what'],
].map(([id, name]) => [`${SITE} ${name} ${id}`, true]));

const key = ({ file, name, id }) => `${file} ${name} ${id}`;

/** One entry per file, package and flaw, from an osv-scanner JSON report. */
export function parse(report, root = '') {
  if (!Array.isArray(report?.results)) throw new Error('osv-scanner gave no report');
  const found = new Map();
  for (const { source, packages } of report.results) {
    const file = source.path.slice(source.path.startsWith(root) ? root.length : 0);
    for (const { package: { name, version }, vulnerabilities = [], groups = [] } of packages) {
      const byId = new Map(vulnerabilities.map(entry => [entry.id, entry]));
      for (const { ids, aliases = [] } of groups) {
        const entries = ids.map(id => byId.get(id)).filter(Boolean);
        const id = [...ids, ...aliases].find(value => value.startsWith('GHSA-')) ?? ids[0];
        // RustSec also lists crates that are only unmaintained or unsound.
        const notice = entries.map(entry => entry.affected?.find(a => a.database_specific?.informational)?.database_specific.informational).find(Boolean);
        const entry = { file, name, version, id, title: entries.find(e => e.summary)?.summary ?? id, notice };
        found.set(key(entry), entry);
      }
    }
  }
  return [...found.values()];
}

/** One entry per system package and flaw, from a Trivy JSON report. */
export function parseImage(report) {
  if (!Array.isArray(report?.Results)) throw new Error('Trivy gave no report');
  return report.Results.flatMap(result => (result.Vulnerabilities ?? []).map(entry => ({
    file: 'server image', name: entry.PkgName, version: entry.InstalledVersion, id: entry.VulnerabilityID,
    title: entry.Title ?? entry.VulnerabilityID,
  })));
}

export function review(head, base = [], accepted = ACCEPTED) {
  const before = new Set(base.map(key));
  const present = new Set(head.map(key));
  const actionable = head.filter(entry => !entry.notice && !accepted.has(key(entry)));
  return {
    added: actionable.filter(entry => !before.has(key(entry))),
    known: actionable.filter(entry => before.has(key(entry))),
    stale: [...accepted.keys()].filter(entry => !present.has(entry)),
  };
}

export const describe = ({ file, name, version, id, title }) => `${name} ${version} in ${file}: ${title} (${id})`;

export function markdown(entries, stale) {
  if (entries.length === 0) return '';
  const link = id => id.startsWith('GHSA-') ? `https://github.com/advisories/${id}`
    : id.startsWith('RUSTSEC-') ? `https://rustsec.org/advisories/${id}` : `https://osv.dev/vulnerability/${id}`;
  const lines = [
    'The daily audit found known vulnerabilities. They do not block other changes; updating the package closes this issue.',
    '',
    '| Package | Where | Problem |', '|---|---|---|',
    ...entries.map(({ file, name, version, id, title }) =>
      `| \`${name}\` ${version} | \`${file}\` | ${title.replace(/[|\r\n]/g, ' ')} ([${id}](${link(id)})) |`),
  ];
  if (stale.length > 0) lines.push('', 'No longer reported, remove them from `ACCEPTED` in `infra/scripts/advisories.mjs`:', ...stale.map(entry => `- \`${entry}\``));
  return `${lines.join('\n')}\n`;
}

const git = (...args) => {
  const { status, stdout, stderr } = spawnSync('git', args, { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  if (status !== 0) throw new Error(`git ${args[0]} failed: ${stderr.trim()}`);
  return stdout;
};

/** Scan the lock files of a commit, or of the checkout when there is none. */
function scan(commit) {
  const directory = mkdtempSync(join(tmpdir(), 'owp-advisories-'));
  try {
    const tracked = git('ls-tree', '-r', '--name-only', commit ?? 'HEAD').split('\n')
      .filter(path => /(^|\/)(Cargo\.lock|package-lock\.json|packages\.lock\.json)$/.test(path));
    for (const path of tracked) {
      mkdirSync(join(directory, dirname(path)), { recursive: true });
      writeFileSync(join(directory, path), commit ? git('show', `${commit}:${path}`) : readFileSync(join(ROOT, path)));
    }
    const { status, stdout, stderr } = spawnSync('docker', ['run', '--rm', '--user', `${process.getuid()}:${process.getgid()}`,
      '-v', `${directory}:/locks:ro`, SCANNER, 'scan', 'source', '--format', 'json', '--all-packages',
      ...tracked.flatMap(path => ['-L', `/locks/${path}`])], { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
    // 0: nothing found, 1: advisories found. Anything else did not scan.
    if (![0, 1].includes(status)) throw new Error(`osv-scanner failed (${status}): ${stderr.trim().split('\n').slice(-5).join('\n')}`);
    const entries = parse(JSON.parse(stdout), '/locks/');
    console.log(`Scanned ${tracked.length} lock files of ${commit ?? 'the checkout'}.`);
    return entries;
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

const json = path => JSON.parse(readFileSync(path, 'utf8'));

function gate({ added, known }) {
  for (const entry of known) console.log(`Already there: ${describe(entry)}`);
  for (const entry of added) console.log(`FAIL new: ${describe(entry)}`);
  if (added.length > 0) process.exitCode = 1;
  else console.log('This change adds no known vulnerability.');
}

function main([mode, value, ...rest]) {
  if (mode === '--base' && value) return gate(review(scan(), scan(value)));
  if (mode === '--images' && rest[0]) return gate(review(parseImage(json(value)), parseImage(json(rest[0]))));
  if (mode === '--report' && value) {
    const head = [...scan(), ...(rest[0] === '--image' ? parseImage(json(rest[1])) : [])];
    const { added, stale } = review(head);
    for (const entry of head.filter(entry => entry.notice)) console.log(`Notice (${entry.notice}): ${describe(entry)}`);
    for (const entry of added) console.log(describe(entry));
    for (const entry of stale) console.log(`No longer reported, remove it from ACCEPTED: ${entry}`);
    writeFileSync(value, markdown(added, stale));
    return console.log(`${added.length} advisories to look at.`);
  }
  throw new Error('Usage: advisories.mjs --base COMMIT | --images CANDIDATE.json PUBLISHED.json | --report FILE [--image PUBLISHED.json]');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2));
