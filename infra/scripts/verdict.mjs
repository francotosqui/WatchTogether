#!/usr/bin/env node
// Say in plain words whether a change works, from the jobs of its Checks run.
//
// It writes the job summary, comments on a pull request that does not work and
// keeps one issue open while main does not work. It fails when the change does
// not work or could not be checked. GitHub already mails whoever pushed about a
// failed run, so a change that works, or a broken dev, sends nothing else.
import { appendFileSync, readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import { client, trackComment, trackIssue } from './github.mjs';

const MARKER = '<!-- owp-verdict -->';

// What each check stands for, and what a person would notice if it fails.
const AREAS = [
  [/^End-to-End \((oldest|newest) Jellyfin/, version => [`Watching together on the ${version === 'oldest' ? 'oldest supported' : 'newest'} Jellyfin`, 'Two people in a real browser could not use a room as they should.']],
  [/^Upgrade/, () => ['Updating from the published version', 'Someone who updates could lose settings, sign-in or saved rooms.']],
  [/^Rust Tests/, () => ['Session server', 'Rooms, chat or playback sync would misbehave, or the server does not build.']],
  [/^Build Server/, () => ['Server image', 'The Docker image does not build, start or stop cleanly.']],
  [/^\.NET Tests/, () => ['Jellyfin plugin', 'The plugin would not load, or its settings or sign-in would fail.']],
  [/^JavaScript/, () => ['Web client', 'The room panel or the sync in the browser would misbehave.']],
  [/^Inbound WebSocket Fuzz/, () => ['Hostile messages', 'A malformed message could crash the server.']],
  [/^Session Load Smoke/, () => ['Several rooms at once', 'The server loses messages or connections with 50 people in 10 rooms.']],
  [/^Release Script/, () => ['Release tools', 'The next version could not be built or published. Installed versions are not affected.']],
  [/^Documentation/, () => ['Website', 'The site does not build or has broken links.']],
  [/^New Advisories/, () => ['Dependencies', 'This change adds a package with a known vulnerability.']],
  [/^Server Image Scan/, () => ['Server image packages', 'This change adds a system package with a known vulnerability.']],
  [/Secret Scan/, () => ['Secrets', 'A password or key may have been committed. Replace it, even after removing it.']],
  [/^CodeQL/, () => ['Code analysis', 'The analysis of the web client failed.']],
];

// A failure here comes from GitHub or the network, not from the change.
const PREPARATION = /^(Set up job|Initialize containers|Checkout|Set up |Setup |Cache |Run actions\/|Run dtolnay\/|Run docker\/setup|Run extractions\/|Install Rust toolchain|Install cargo-fuzz|Post )/;

const OK = new Set(['success', 'skipped', 'neutral']);

export function area(job) {
  const name = job.split(' / ').pop();
  for (const [pattern, text] of AREAS) {
    const match = name.match(pattern);
    if (match) {
      const [title, meaning] = text(...match.slice(1));
      return { title, meaning };
    }
  }
  return { title: name, meaning: 'This check failed.' };
}

const clean = line => line.replace(/^\d{4}-\d\d-\d\dT\S+Z /, '').replace(/\x1b\[[0-9;]*[A-Za-z]/g, '').replace(/[\x00-\x08\x0b-\x1f\x7f]/g, '').trimEnd();

// What a registry or a download prints when the network fails.
const NETWORK = /TLS handshake timeout|i\/o timeout|ETIMEDOUT|ECONNRESET|EAI_AGAIN|Temporary failure in name resolution|toomanyrequests|connection reset by peer|error (?:from registry|pulling image)|Client\.Timeout exceeded|\b50[234] (?:Bad Gateway|Service Unavailable|Gateway Time-?out)/i;

/** The failing tests or errors that a job's log names, or else how it ended. */
export function failures(log, limit = 5) {
  const lines = log.split('\n').map(clean);
  const end = lines.findIndex(line => /^##\[error\]Process completed/.test(line));
  const output = end < 0 ? lines : lines.slice(0, end);
  const found = [];
  output.forEach((line, index) => {
    let match;
    // Node's spec reporter closes with the failing tests, without their suites.
    if (line === '✖ failing tests:') {
      for (const next of output.slice(index + 1)) {
        const failed = next.match(/^✖ (.+) \([\d.]+ms\)$/);
        if (failed) found.push(failed[1]);
      }
    }
    // Playwright closes with "N failed" and the list; retried tests that passed are under "flaky".
    if (/^ {2}\d+ failed$/.test(line)) {
      for (let next = index + 1; /^ {4}\S/.test(output[next] ?? ''); next++) found.push(output[next].trim().replace(/^\S+ › /, '').replace(/[\s─]+$/, ''));
    } else if ((match = line.match(/^test (\S+) \.\.\. FAILED$/))) found.push(match[1]);
    else if ((match = line.match(/^\s*Failed (\S+)\s+\[/))) found.push(match[1]);
    else if ((match = line.match(/^\s*not ok \d+ - (.+)$/))) {
      // A suite fails because of the tests inside it, which are already listed.
      const rest = output.slice(index + 1);
      const details = rest.slice(0, rest.findIndex(next => /^\s*(\.\.\.$|(not )?ok )/.test(next)) >>> 0);
      if (!details.some(next => /failureType: 'subtestsFailed'/.test(next))) found.push(match[1]);
    } else if ((match = line.match(/^FAIL (.+)$/))) found.push(match[1]);
    else if (/^error(\[E\d+\])?: (?!could not compile|recipe|test failed)/.test(line) || /: error (CS|NU|MSB)\d+: /.test(line)) {
      const place = output[index + 1]?.match(/^\s*--> (\S+)/);
      found.push(place ? `${line} (${place[1]})` : line.replace(/^\/\S*\/WatchTogether\//, '').replace(/ \[\/\S+\]$/, ''));
    }
  });
  const named = [...new Set(found)];
  const network = named.length === 0 && output.slice(-25).some(line => NETWORK.test(line));
  if (named.length === 0) {
    const last = output.filter(line => line.trim() && !/^##\[|^\s+\S+: |^[\s~^]+$/.test(line)).slice(-1);
    named.push(...last);
  }
  const shown = named.slice(0, limit).map(name => name.trim().slice(0, 220));
  if (named.length > limit) shown.push(`and ${named.length - limit} more`);
  return { names: shown, network };
}

const stateOf = problems => problems.length === 0 ? 'works' : problems.every(problem => problem.inconclusive) ? 'unknown' : 'broken';

/** Add what each log says; a network failure is not the fault of the change. */
export function explain(verdict, logs) {
  for (const problem of verdict.problems) {
    const log = logs.get(problem.id);
    if (log === undefined || problem.inconclusive) continue;
    const { names, network } = failures(log);
    Object.assign(problem, { names, inconclusive: network });
  }
  return { ...verdict, state: stateOf(verdict.problems) };
}

/** What the jobs of a run mean. `needs` catches a job that never started. */
export function judge(jobs, needs = {}) {
  const problems = [];
  for (const job of jobs) {
    if (job.status !== 'completed' || OK.has(job.conclusion)) continue;
    const step = job.steps?.find(entry => entry.conclusion === 'failure' || entry.conclusion === 'timed_out')?.name;
    const inconclusive = job.conclusion === 'cancelled' || (job.conclusion === 'failure' && (!step || PREPARATION.test(step)));
    problems.push({ id: job.id, url: job.html_url, job: job.name, step, inconclusive,
      late: job.conclusion === 'timed_out', ...area(job.name) });
  }
  const group = name => jobs.some(job => job.name === name || job.name.startsWith(`${name} / `));
  for (const [name, { result }] of Object.entries(needs)) {
    if (OK.has(result) || problems.length > 0) continue;
    problems.push({ job: name, title: name, meaning: group(name) ? 'This check failed.' : 'This check never started.', inconclusive: true });
  }
  const checked = [...new Set(jobs.filter(job => job.conclusion === 'success' && AREAS.some(([pattern]) => pattern.test(job.name.split(' / ').pop())))
    .map(job => area(job.name).title))].filter(title => !problems.some(problem => problem.title === title));
  return { state: stateOf(problems), problems, checked };
}

const HEADLINES = {
  works: ['✅', 'works'],
  broken: ['❌', 'does not work'],
  unknown: ['⚠️', 'could not be checked'],
};

export const headline = (state, subject) => `${HEADLINES[state][0]} ${subject} ${HEADLINES[state][1]}`;

// Names come from logs, so they go inside code spans, where nothing is rendered.
const code = text => `\`${text.replace(/`/g, "'")}\``;

export function markdown({ state, problems, checked }, subject) {
  const lines = [`### ${headline(state, subject)}`, ''];
  // The same failure on several parts or versions is one entry per area.
  const real = problems.filter(problem => !problem.inconclusive);
  const other = problems.filter(problem => problem.inconclusive);
  for (const title of new Set(real.map(problem => problem.title))) {
    const same = real.filter(problem => problem.title === title);
    lines.push(`**${title}.** ${same[0].meaning}`);
    for (const problem of same) {
      const where = problem.late ? 'did not finish in time' : problem.step ? `failed at “${problem.step}”` : 'failed';
      lines.push(`- [${problem.job}](${problem.url}) ${where}`, ...(problem.names ?? []).map(name => `  - ${code(name)}`));
    }
    lines.push('');
  }
  if (other.length > 0) {
    lines.push('**Not checked.** GitHub could not prepare these checks, which says nothing about the change. Run the failed jobs again.',
      ...other.map(problem => `- ${problem.url ? `[${problem.job}](${problem.url})` : code(problem.job)}`), '');
  }
  if (checked.length > 0) lines.push(`Passed: ${checked.map(title => title.startsWith('Jellyfin') ? title : title[0].toLowerCase() + title.slice(1)).join(', ')}.`);
  return lines.join('\n').trimEnd();
}

async function main() {
  const { GITHUB_RUN_ID: run, GITHUB_EVENT_NAME: event, GITHUB_REF_NAME: branch, GITHUB_SHA: sha, NEEDS, GITHUB_STEP_SUMMARY: summary } = process.env;
  const github = client();
  const jobs = await github.all(`/actions/runs/${run}/jobs?filter=latest`, 'jobs');
  const judged = judge(jobs, JSON.parse(NEEDS));
  const logs = new Map();
  for (const { id, job } of judged.problems.filter(problem => problem.id && !problem.inconclusive)) {
    await github.text(`/actions/jobs/${id}/logs`).then(log => logs.set(id, log), error => console.log(`No log for ${job}: ${error.message}`));
  }
  const verdict = explain(judged, logs);

  const pull = event === 'pull_request' ? JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, 'utf8')).pull_request : null;
  const subject = pull ? 'This change' : `\`${branch}\``;
  const text = markdown(verdict, subject);
  console.log(text);
  if (summary) appendFileSync(summary, `${text}\n`);

  try {
    if (pull) {
      await trackComment(github, pull.number, MARKER, `${text}\n\n<sub>Commit ${pull.head.sha.slice(0, 8)}</sub>`,
        verdict.state === 'works');
    } else if (event === 'push' && branch === 'main' && verdict.state !== 'unknown') {
      // An older run that ends late must not speak for the branch.
      const { commit } = await github.json('GET', `/branches/${encodeURIComponent(branch)}`);
      if (commit.sha === sha) {
        const body = verdict.state === 'broken' ? `${text}\n\nCommit ${sha}` : '';
        console.log(await trackIssue(github, `The ${branch} branch does not work`, body, `\`${branch}\` works again since ${sha}.`));
      }
    }
  } catch (error) {
    // Pull requests from forks get a read-only token; the check still reports.
    if (error.status !== 403) throw error;
    console.log(`Not published: ${error.message}`);
  }

  if (verdict.state !== 'works') {
    const titles = [...new Set(verdict.problems.map(problem => problem.title))].join(', ');
    console.log(`::error title=${headline(verdict.state, pull ? 'This change' : branch)}::${titles}`);
    process.exitCode = 1;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main();
