#!/usr/bin/env node
// Print the spec files of one part of the suite: part.js PART PARTS. The parts
// take about the same time, which Playwright's --shard does not look at. A file
// that is not listed below still runs, counted as an average one.
const { readdirSync } = require('node:fs');
const { join } = require('node:path');

// Seconds on a GitHub runner, for the files far from the average.
const SECONDS = {
  'proxy-reconnect': 190, 'room-lifecycle': 115, 'watch-party': 77, 'room-queue': 76,
  'room-queue-suggestions': 60, 'room-skip-intro': 45, 'start-when-ready': 44, 'native-player': 0,
};
const AVERAGE = 20;

function parts(names, count) {
  const seconds = name => SECONDS[name.replace('.spec.js', '')] ?? AVERAGE;
  const result = Array.from({ length: count }, () => ({ total: 0, files: [] }));
  // The longest first, each to the part with the least work so far.
  for (const name of [...names].sort((a, b) => seconds(b) - seconds(a) || a.localeCompare(b))) {
    const part = result.reduce((least, other) => (other.total < least.total ? other : least));
    part.total += seconds(name);
    part.files.push(`tests/${name}`);
  }
  return result.map(({ files }) => files);
}

const [part, count] = process.argv.slice(2).map(Number);
if (!(part >= 1 && part <= count)) throw new Error('Usage: part.js PART PARTS');
const names = readdirSync(join(__dirname, 'tests')).filter(name => name.endsWith('.spec.js'));
console.log(parts(names, count)[part - 1].join(' '));
