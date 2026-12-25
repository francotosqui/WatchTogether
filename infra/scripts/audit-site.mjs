#!/usr/bin/env node
// Audit the site's npm dependencies, tolerating only the advisories below.
//
// Each one is a denial of service or a selector injection that needs hostile
// HTML, CSS or feeds. The site parses only its own pages and styles, while it
// builds, and publishes static files: none of this code reaches a visitor or a
// WatchTogether installation. The patched versions do not fit the ranges that
// Astro (through svgo) and cheerio accept. Remove an entry once they do; the
// script names the ones that are no longer needed.
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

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
]);

export function review(report, accepted = ACCEPTED) {
  if (!report || typeof report.vulnerabilities !== 'object' || report.vulnerabilities === null) {
    throw new Error(`npm audit gave no report: ${report?.message ?? report?.error?.summary ?? 'unknown error'}`);
  }
  const found = new Map();
  for (const { via } of Object.values(report.vulnerabilities)) {
    for (const advisory of via) {
      // A string names another vulnerable package, which has its own entry.
      if (typeof advisory === 'string') continue;
      const id = advisory.url.split('/').pop();
      found.set(`${id} ${advisory.name}`, { id, name: advisory.name, severity: advisory.severity, title: advisory.title });
    }
  }
  const advisories = [...found.values()];
  const isAccepted = ({ id, name }) => accepted.get(id) === name;
  return {
    rejected: advisories.filter((advisory) => !isAccepted(advisory)),
    tolerated: advisories.filter(isAccepted),
    stale: [...accepted.keys()].filter((id) => !advisories.some((advisory) => advisory.id === id)),
  };
}

function main() {
  const site = fileURLToPath(new URL('../../docs/', import.meta.url));
  const audit = spawnSync('npm', ['audit', '--json'], { cwd: site, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  if (audit.error) throw audit.error;
  const { rejected, tolerated, stale } = review(JSON.parse(audit.stdout));
  for (const { id, name, title } of tolerated) console.log(`Accepted: ${id} ${name}: ${title}`);
  for (const id of stale) console.log(`No longer reported, remove it from ACCEPTED: ${id}`);
  for (const { id, name, severity, title } of rejected) console.error(`Not accepted: ${id} ${name} (${severity}): ${title}`);
  if (rejected.length > 0) process.exitCode = 1;
  else console.log('No other advisories affect the site.');
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
