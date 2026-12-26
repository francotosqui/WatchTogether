// The few GitHub REST calls the workflow scripts need. No npm dependencies.
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const BOT = 'github-actions[bot]';

export function client({ repository = process.env.GITHUB_REPOSITORY, token = process.env.GITHUB_TOKEN,
  api = process.env.GITHUB_API_URL ?? 'https://api.github.com' } = {}) {
  const request = async (method, path, body) => {
    const response = await fetch(`${api}/repos/${repository}${path}`, {
      method,
      headers: { Authorization: `Bearer ${token}`, Accept: 'application/vnd.github+json', 'X-GitHub-Api-Version': '2022-11-28' },
      body: body && JSON.stringify(body),
      signal: AbortSignal.timeout(30_000),
    });
    if (!response.ok) {
      const error = new Error(`${method} ${path}: HTTP ${response.status}`);
      error.status = response.status;
      throw error;
    }
    return response;
  };
  const json = async (...args) => (await request(...args)).json();
  return {
    json,
    text: async path => (await request('GET', path)).text(),
    async all(path, field) {
      const items = [];
      for (let page = 1; page <= 10; page++) {
        const body = await json('GET', `${path}${path.includes('?') ? '&' : '?'}per_page=100&page=${page}`);
        const batch = field ? body[field] : body;
        items.push(...batch);
        if (batch.length < 100) break;
      }
      return items;
    },
  };
}

/**
 * Keep one open issue per title while there is something to report: open it,
 * update it when the text changes, and close it when the text is empty.
 */
export async function trackIssue(github, title, body, solved) {
  const open = (await github.all('/issues?state=open')).find(issue =>
    issue.title === title && issue.user.login === BOT && !issue.pull_request);
  if (!body) {
    if (!open) return 'nothing to report';
    await github.json('POST', `/issues/${open.number}/comments`, { body: solved });
    await github.json('PATCH', `/issues/${open.number}`, { state: 'closed', state_reason: 'completed' });
    return `closed issue ${open.number}`;
  }
  if (!open) return `opened issue ${(await github.json('POST', '/issues', { title, body, labels: ['bug'] })).number}`;
  if (open.body.trim() === body.trim()) return `issue ${open.number} already says so`;
  await github.json('PATCH', `/issues/${open.number}`, { body });
  await github.json('POST', `/issues/${open.number}/comments`, { body: `This changed:\n\n${body}` });
  return `updated issue ${open.number}`;
}

/** Keep one comment per marker on a pull request; `quiet` updates it but does not start it. */
export async function trackComment(github, number, marker, text, quiet = false) {
  const body = `${marker}\n${text}`;
  const own = (await github.all(`/issues/${number}/comments`)).find(comment =>
    comment.user.login === BOT && comment.body.startsWith(marker));
  if (own) await github.json('PATCH', `/issues/comments/${own.id}`, { body });
  else if (!quiet) await github.json('POST', `/issues/${number}/comments`, { body });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [title, file, solved] = process.argv.slice(2);
  if (!solved) throw new Error('Usage: github.mjs ISSUE_TITLE BODY_FILE SOLVED_TEXT');
  console.log(await trackIssue(client(), title, readFileSync(file, 'utf8').trim(), solved));
}
