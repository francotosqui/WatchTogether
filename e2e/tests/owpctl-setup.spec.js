// The guided setup page of `owpctl`, on its own: Playwright serves the page and
// a mocked API on a made-up origin, so no Jellyfin, server or network is used.
const fs = require('node:fs');
const path = require('node:path');
const { test, expect } = require('@playwright/test');

const ORIGIN = 'http://owpctl.test';
const HTML = fs.readFileSync(path.join(__dirname, '../../src/owpctl/assets/ui/index.html'), 'utf8');
// What `web::secure_headers` sends, so the page has to live within it.
const CSP =
  "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; form-action 'none'; frame-ancestors 'none'";
const PASSWORD = 'mock-password';
const OPERATIONS = ['docker', 'plugin', 'secret', 'session_server', 'verify'];
const BACKUP = '/home/demo/.local/state/openwatchparty/backups/20261229T120000Z';

const check = (id, status, summary) => ({ id, status, summary });
const steps = (done = 0, current) =>
  OPERATIONS.map((id, index) => {
    if (index < done) return { id, status: 'done', detail: `${id} is done` };
    if (index === done && current) {
      return { id, status: current, detail: current === 'failed' ? 'docker pull failed' : undefined };
    }
    return { id, status: 'pending' };
  });

/** What owpctl would answer; tests change it between requests. */
class Owpctl {
  constructor(options = {}) {
    this.options = { serverName: 'Home', publicUrl: 'https://jellyfin.example.com', ...options };
    this.requests = [];
    this.verifies = [];
    this.state = {
      phase: 'disconnected',
      owpctl_version: '1.0.0',
      operations: steps(),
      verification: [],
      dry_run: Boolean(options.dryRun),
      configured: Boolean(options.configured),
      suggested: {
        jellyfin_url: 'http://localhost:8096',
        public_url: this.options.publicUrl,
        session: 'proxy',
        proxy_location: 'host',
        runtime: 'docker',
        name: 'jellyfin',
        port: 3000,
        log_level: 'info',
      },
    };
  }

  posts(route) {
    return this.requests.filter((request) => request.route === route);
  }

  connect(body) {
    if (body.password !== PASSWORD) return [400, { error: 'wrong user name or password' }];
    this.state.phase = 'connected';
    this.state.jellyfin = {
      url: body.url,
      version: '12.4.0',
      server_name: this.options.serverName,
      user: body.username,
      checks: [
        check('jellyfin', 'pass', `Jellyfin 12.4.0 (${this.options.serverName})`),
        check('administrator', 'pass', `Signed in as ${body.username}`),
        check('versions', 'pass', 'Jellyfin 12.4.0 supports WatchTogether 1.0.0'),
        check('plugin', 'warning', 'Not installed yet: the Install step adds it'),
      ],
    };
    return [200, this.state];
  }

  addresses(body) {
    const url = new URL(body.public_url);
    const scheme = url.protocol === 'https:' ? 'wss' : 'ws';
    const direct = body.session === 'direct';
    const listen = body.listen || (direct ? '0.0.0.0' : { host: '127.0.0.1', docker: '172.17.0.1', other: '0.0.0.0' }[body.proxy_location]);
    const websocket = direct ? `ws://${url.hostname}:${body.port}/ws` : `${scheme}://${url.host}/ws`;
    const upstream = `${listen}:${body.port}`;
    this.state.phase = 'planned';
    this.state.operations = steps();
    this.state.verification = [];
    delete this.state.error;
    this.state.addresses = {
      websocket_url: websocket,
      listen: upstream,
      allowed_origins: [url.origin],
      checks: [
        check('websocket', 'pass', `${url.protocol.slice(0, -1)} Jellyfin with a ${websocket.split(':')[0]} session server: browsers allow it`),
        check('origins', 'pass', `The session server will accept ${url.origin}`),
        check('listen', 'pass', `${upstream}: ${listen === '127.0.0.1' ? 'only this machine can reach it' : 'this machine and its containers can reach it'}`),
      ],
      ...(direct
        ? {}
        : {
            upstream,
            snippets: {
              caddy: `${url.host} {\n    handle /ws {\n        reverse_proxy ${upstream}\n    }\n    handle /invite {\n        reverse_proxy ${upstream}\n    }\n    # Your other lines for this host stay as they are.\n}\n`,
              nginx: `# Inside the server block of ${url.host}\nlocation = /ws {\n    proxy_pass http://${upstream};\n    proxy_http_version 1.1;\n    proxy_set_header Upgrade $http_upgrade;\n    proxy_set_header Connection "upgrade";\n    proxy_set_header Host $host;\n    proxy_read_timeout 86400s;\n}\nlocation = /invite {\n    proxy_pass http://${upstream};\n    proxy_set_header Host $host;\n}\n`,
              traefik: `http:\n  routers:\n    owp-session:\n      rule: "Host(\`${url.host}\`) && (Path(\`/ws\`) || Path(\`/invite\`))"\n      service: owp-session\n  services:\n    owp-session:\n      loadBalancer:\n        servers:\n          - url: "http://${upstream}"\n`,
            },
          }),
    };
    return [200, this.state];
  }

  install() {
    if (this.state.dry_run) {
      return [200, { ...this.state, plan: { version: '1.0.0', image: 'ghcr.io/francotosqui/watchtogether-session-server:1.0.0', operations: ['validate Docker and Jellyfin', 'install or update the Jellyfin plugin'] } }];
    }
    this.state.phase = 'installing';
    this.state.operations = steps(2, 'running');
    this.state.verification = [];
    delete this.state.error;
    return [202, this.state];
  }

  fail() {
    Object.assign(this.state, {
      phase: 'failed',
      operations: steps(3, 'failed'),
      error: 'docker pull failed',
      backup: BACKUP,
    });
  }

  succeed(verification = []) {
    this.state.configured = true;
    this.state.operations = steps(5);
    this.state.verification = verification;
    this.state.phase = verification.some((c) => c.id === 'websocket' && c.status === 'pass') ? 'verified' : 'installed';
    delete this.state.error;
  }

  verify() {
    const passes = this.verifies.shift() ?? true;
    this.state.verification = [
      passes
        ? check('websocket', 'pass', 'Authenticated WebSocket ping/pong succeeded (RTT 18 ms)')
        : check('websocket', 'fail', `could not reach ${this.state.addresses.websocket_url}: nothing answered`),
    ];
    this.state.phase = passes ? 'verified' : 'installed';
    return [200, this.state];
  }

  disconnect() {
    delete this.state.jellyfin;
    delete this.state.addresses;
    Object.assign(this.state, { phase: 'disconnected', operations: steps(), verification: [] });
    return [200, this.state];
  }

  async serve(page) {
    await page.route(`${ORIGIN}/**`, async (route) => {
      const request = route.request();
      const url = new URL(request.url());
      if (url.pathname === '/') {
        return route.fulfill({ contentType: 'text/html', headers: { 'content-security-policy': CSP }, body: HTML });
      }
      if (url.pathname === '/api/report') {
        return route.fulfill({
          json: {
            owpctl_version: '1.0.0',
            instance: null,
            report: { overall: 'pass', checks: [check('docker', 'pass', '29.1.3')] },
          },
        });
      }
      const name = url.pathname.replace('/api/setup', '').slice(1);
      const headers = request.headers();
      const body = request.postData() ? request.postDataJSON() : undefined;
      this.requests.push({ route: name || 'state', method: request.method(), headers, body });
      if (this.down) return route.abort('connectionrefused');
      if (this.refuse) return route.fulfill({ status: this.refuse[0], json: { error: this.refuse[1] } });
      const [status, answer] = request.method() === 'GET' ? [200, this.state] : this[name](body);
      return route.fulfill({ status, json: answer });
    });
  }
}

async function open(page, options, hash = '#setup') {
  const owpctl = new Owpctl(options);
  await owpctl.serve(page);
  await page.goto(`${ORIGIN}/?token=launch-token${hash}`);
  return owpctl;
}

const step = (page, number) => page.locator(`#step-${number}`);
const heading = (page, number) => step(page, number).locator('h2');
const button = (page, name) => page.getByRole('button', { name, exact: true });

async function signIn(page, password = PASSWORD) {
  await page.getByLabel('Administrator username').fill('admin');
  await page.getByLabel('Password').fill(password);
  await button(page, 'Connect').click();
}

/** Connected, on the Addresses step. */
async function atAddresses(page, options) {
  const owpctl = await open(page, options);
  await signIn(page);
  await button(page, 'Continue').click();
  await expect(heading(page, 2)).toBeVisible();
  return owpctl;
}

/** Addresses checked and Install pressed. */
async function installing(page, options, session = 'proxy') {
  const owpctl = await atAddresses(page, options);
  if (session === 'direct') await page.getByLabel('Directly, without a proxy').check();
  await button(page, 'Continue').click();
  await button(page, 'Install').click();
  await expect(heading(page, 3)).toBeVisible();
  return owpctl;
}

const overflows = (page) => page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);

test('the view follows the address, and the token leaves it', async ({ page }) => {
  await open(page, {}, '');
  await expect(heading(page, 1)).toBeVisible();
  expect(page.url()).toBe(`${ORIGIN}/`);

  await page.getByRole('link', { name: 'Dashboard' }).click();
  await expect(page.getByRole('heading', { name: 'WatchTogether diagnostics' })).toBeVisible();
  await expect(page.getByText('All checks passed')).toBeVisible();
  await expect(page.getByText('Read-only')).toHaveCount(0);
  await expect(heading(page, 1)).toBeHidden();
});

test('a configured installation opens on the dashboard, unless setup is asked for', async ({ page }) => {
  await open(page, { configured: true }, '');
  await expect(page.getByText('All checks passed')).toBeVisible();
  await expect(heading(page, 1)).toBeHidden();

  await page.goto(`${ORIGIN}/?token=again#setup`);
  await expect(heading(page, 1)).toBeVisible();
  expect(page.url()).toBe(`${ORIGIN}/#setup`);
});

test('connecting clears the password, whatever the answer', async ({ page }) => {
  const owpctl = await open(page);
  await expect(page.getByLabel('Jellyfin URL from this machine')).toHaveValue('http://localhost:8096');
  await expect(button(page, 'Continue')).toBeDisabled();

  await signIn(page, 'wrong');
  await expect(page.getByRole('alert')).toHaveText('wrong user name or password');
  await expect(page.getByLabel('Password')).toHaveValue('');
  await expect(button(page, 'Continue')).toBeDisabled();

  await signIn(page);
  await expect(step(page, 1).getByText('Signed in as admin')).toBeVisible();
  await expect(page.getByLabel('Password')).toHaveValue('');
  await expect(page.getByRole('alert')).toHaveCount(0);
  await expect(button(page, 'Continue')).toBeEnabled();
  for (const request of owpctl.posts('connect')) {
    expect(request.headers['x-owp-csrf']).toBe('1');
  }
  expect(await page.evaluate(() => [localStorage.length, sessionStorage.length])).toEqual([0, 0]);
});

test('the addresses are checked before installing', async ({ page }) => {
  const owpctl = await atAddresses(page);
  await expect(page.locator('#ws-proxy')).toHaveText('wss://jellyfin.example.com/ws');
  await expect(page.getByLabel('Directly, without a proxy')).toBeDisabled();
  await expect(page.getByText('Not with an https address')).toBeVisible();
  await expect(page.getByLabel('Session server address')).toBeDisabled();
  await expect(page.getByLabel('The proxy runs')).toBeEnabled();
  await expect(button(page, 'Install')).toBeHidden();

  await button(page, 'Continue').click();
  await expect(step(page, 2).getByText('The session server will accept https://jellyfin.example.com')).toBeVisible();
  await expect(page.locator('#summary')).toContainText('Add the WatchTogether plugin 1.0.0');
  await expect(page.locator('#summary')).toContainText('whoever is watching is interrupted');
  await expect(page.locator('#summary')).toContainText('listening on 127.0.0.1:3000');
  expect(owpctl.posts('addresses')[0].body).toEqual({
    public_url: 'https://jellyfin.example.com',
    session: 'proxy',
    proxy_location: 'host',
    runtime: 'docker',
    name: 'jellyfin',
    port: 3000,
    log_level: 'info',
  });

  // Anything changed: what was checked is no longer true.
  await page.getByLabel('Jellyfin address viewers use').fill('http://nas.lan:8096');
  await expect(button(page, 'Install')).toBeHidden();
  await expect(step(page, 2).getByText('The session server will accept')).toHaveCount(0);
  await expect(page.locator('#ws-proxy')).toHaveText('ws://nas.lan:8096/ws');
  await expect(page.locator('#ws-direct')).toHaveText('ws://nas.lan:3000/ws');

  await page.getByLabel('Directly, without a proxy').check();
  await expect(page.getByLabel('The proxy runs')).toBeDisabled();
  await page.getByLabel('On its own address').check();
  await expect(page.getByLabel('Session server address')).toBeEnabled();
  await page.getByLabel('Session server address').fill('wss://watch.example.com/ws');
  await page.getByLabel('Jellyfin runs as').selectOption('systemd');
  await expect(page.getByLabel('Unit name')).toBeEnabled();
  await page.getByLabel('Jellyfin runs as').selectOption('external');
  await expect(page.getByLabel('Container name')).toBeDisabled();
  await page.getByText('Advanced', { exact: true }).click();
  await expect(page.getByLabel('Listens on')).toHaveValue('');
  await page.getByLabel('Listens on').fill('10.0.0.5');
  await button(page, 'Continue').click();
  await expect(button(page, 'Install')).toBeVisible();
  const sent = owpctl.posts('addresses')[1].body;
  expect(sent).toMatchObject({ session: 'own', own_url: 'wss://watch.example.com/ws', runtime: 'external', listen: '10.0.0.5' });
  expect(sent).not.toHaveProperty('name');
});

test('a port out of range is not sent', async ({ page }) => {
  const owpctl = await atAddresses(page);
  await page.getByText('Advanced', { exact: true }).click();
  await page.getByLabel('Session server port').fill('70000');
  await button(page, 'Continue').click();
  await expect(page.getByRole('alert')).toHaveText('The port must be from 1 to 65535.');
  expect(owpctl.posts('addresses')).toHaveLength(0);
});

test('one installation per double click, with progress, failure and retry', async ({ page }) => {
  const owpctl = await atAddresses(page);
  await button(page, 'Continue').click();
  await button(page, 'Install').dblclick();
  await expect(heading(page, 3)).toBeFocused();
  await expect(button(page, 'Installing…')).toBeDisabled();
  await expect(button(page, 'Back')).toBeDisabled();
  await expect(step(page, 3).getByText('In progress: Generate the JWT secret')).toHaveCount(1);
  await expect(page.locator('#announce')).toHaveText('Step 3 of 5: Generate the JWT secret and set it on both sides');
  await expect(step(page, 3).locator('.operation.complete')).toHaveCount(2);
  expect(owpctl.posts('install')).toHaveLength(1);

  owpctl.fail();
  await expect(page.locator('#install-error')).toHaveText('docker pull failed');
  await expect(page.locator('#backup')).toContainText(BACKUP);
  await expect(step(page, 3).locator('.operation.failed')).toContainText('Start the session server');
  await expect(button(page, 'Back')).toBeEnabled();

  await button(page, 'Try again').click();
  await expect(button(page, 'Installing…')).toBeDisabled();
  expect(owpctl.posts('install')).toHaveLength(2);
  owpctl.succeed();
  await expect(heading(page, 4)).toBeVisible();
  await expect(heading(page, 4)).toBeFocused();
});

test('reloading comes back to the running installation', async ({ page }) => {
  const owpctl = await installing(page);
  await page.reload();
  await expect(heading(page, 3)).toBeVisible();
  await expect(button(page, 'Installing…')).toBeDisabled();
  owpctl.succeed();
  await expect(heading(page, 4)).toBeVisible();
  await expect(step(page, 4)).toContainText('to the session server at 127.0.0.1:3000');
  await page.reload();
  await expect(heading(page, 4)).toBeVisible();
});

test('the connection check fails, then passes', async ({ page }) => {
  const owpctl = await installing(page);
  owpctl.succeed();
  await expect(page.locator('#code-caddy')).toContainText('reverse_proxy 127.0.0.1:3000');
  await expect(page.locator('#proxy-note')).toContainText('Paste it into the proxy yourself');
  await expect(button(page, 'Continue')).toBeDisabled();

  owpctl.verifies = [false, true];
  await button(page, 'Check the connection').click();
  await expect(step(page, 4).getByText('nothing answered')).toBeVisible();
  await expect(button(page, 'Continue')).toBeDisabled();
  await button(page, 'Check the connection').click();
  await expect(step(page, 4).getByText('ping/pong succeeded')).toBeVisible();
  await button(page, 'Continue').click();

  await expect(page.getByText('WatchTogether is ready')).toBeVisible();
  await expect(page.locator('#verified-at')).toContainText('Last run');
  await expect(page.locator('#done-summary')).toHaveText(
    'Plugin 1.0.0 · Session server 1.0.0 · wss://jellyfin.example.com/ws',
  );
  const link = page.getByRole('link', { name: 'Open Jellyfin' });
  await expect(link).toHaveAttribute('href', 'https://jellyfin.example.com/');
  await expect(link).toHaveAttribute('rel', 'noopener noreferrer');
  await expect(link).toHaveAttribute('target', '_blank');

  await button(page, 'Sign out').click();
  await expect(heading(page, 1)).toBeVisible();
  await expect(page.getByText('Signed out of Jellyfin.')).toBeVisible();
  expect(owpctl.posts('disconnect')).toHaveLength(1);
});

test('skipping the check ends as not verified, with a way back', async ({ page }) => {
  const owpctl = await installing(page);
  owpctl.succeed();
  await button(page, 'Skip for now').click();
  await expect(page.getByText('Installed. The public address is not verified yet')).toBeVisible();
  await expect(page.getByText('WatchTogether is ready')).toHaveCount(0);
  await button(page, 'Back to the reverse proxy').click();
  await expect(heading(page, 4)).toBeVisible();
});

test('a proxy in a container is explained', async ({ page }) => {
  const owpctl = await atAddresses(page);
  await page.getByLabel('The proxy runs').selectOption('docker');
  await button(page, 'Continue').click();
  await button(page, 'Install').click();
  owpctl.succeed();
  await expect(page.locator('#proxy-note')).toContainText('172.17.0.1 is this machine as its containers see it');
});

test('without a proxy the installation checks itself', async ({ page }) => {
  const options = { publicUrl: 'http://192.168.1.10:8096' };
  const owpctl = await installing(page, options, 'direct');
  owpctl.succeed([check('websocket', 'fail', 'could not reach the server')]);
  await expect(step(page, 3).getByText('could not reach the server')).toBeVisible();
  await button(page, 'Continue').click();
  await expect(page.getByText('Installed. The public address is not verified yet')).toBeVisible();
  await button(page, 'Check again').click();
  await expect(page.getByText('WatchTogether is ready')).toBeVisible();
  expect(owpctl.posts('verify')).toHaveLength(1);
});

test('a dry run shows the plan and stops', async ({ page }) => {
  const owpctl = await atAddresses(page, { dryRun: true });
  await expect(page.getByText('Dry run: nothing will be installed or changed.')).toBeVisible();
  await button(page, 'Continue').click();
  await button(page, 'Install').click();
  await expect(page.locator('#summary')).toContainText('Plan for 1.0.0 (dry run, nothing was changed)');
  await expect(page.locator('#summary')).toContainText('install or update the Jellyfin plugin');
  await expect(heading(page, 2)).toBeVisible();
  expect(owpctl.posts('install')).toHaveLength(1);
});

test('what the server says is shown as text', async ({ page }) => {
  const serverName = '<img src=x onerror="document.title=1"><b>Home</b>';
  await open(page, { serverName });
  await signIn(page);
  await expect(step(page, 1).getByText(serverName)).toBeVisible();
  await expect(page.locator('#step-1 img, #step-1 b')).toHaveCount(0);
  expect(await page.title()).toBe('WatchTogether');
});

test('an ended session, a stopped owpctl and a conflict are told apart', async ({ page }) => {
  const owpctl = await atAddresses(page);
  owpctl.refuse = [409, 'another step is still running'];
  await button(page, 'Continue').click();
  await expect(page.getByRole('alert')).toHaveText('another step is still running');
  owpctl.refuse = [403, 'invalid setup session'];
  await button(page, 'Continue').click();
  await expect(page.getByRole('alert')).toContainText('Run owpctl setup --web again');
  owpctl.refuse = undefined;
  owpctl.down = true;
  await button(page, 'Continue').click();
  await expect(page.getByRole('alert')).toContainText('no longer running');
  await expect(button(page, 'Continue')).toBeEnabled();
});

test('the keyboard is enough', async ({ page }) => {
  const owpctl = await open(page);
  await page.getByLabel('Administrator username').fill('admin');
  await page.getByLabel('Password').fill(PASSWORD);
  await page.keyboard.press('Enter');
  await expect(step(page, 1).getByText('Signed in as admin')).toBeVisible();
  await button(page, 'Continue').press('Enter');
  await expect(heading(page, 2)).toBeFocused();

  await page.getByLabel('Jellyfin address viewers use').press('Enter');
  await expect(button(page, 'Install')).toBeVisible();
  // Enter in a field never installs: that restarts Jellyfin.
  await page.getByLabel('Jellyfin address viewers use').press('Enter');
  await expect(button(page, 'Install')).toBeVisible();
  expect(owpctl.posts('install')).toHaveLength(0);
  await button(page, 'Install').press('Enter');
  await expect(heading(page, 3)).toBeFocused();
  owpctl.succeed();

  await expect(heading(page, 4)).toBeVisible();
  await page.getByRole('tab', { name: 'Caddy' }).focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('tab', { name: 'nginx' })).toBeFocused();
  await expect(page.locator('#code-nginx')).toBeVisible();
  await expect(page.locator('#code-caddy')).toBeHidden();
  // No clipboard permission here: the text is left selected instead.
  await page.evaluate(() => {
    Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true });
  });
  await page.locator('#panel-nginx .copy').press('Enter');
  await expect(page.locator('#panel-nginx .copy')).toHaveText('Selected, copy it');
  expect(await page.evaluate(() => getSelection().toString())).toContain('location = /ws');
});

test('fits a 375 px screen on every step', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 800 });
  const owpctl = await open(page, { publicUrl: 'https://a-rather-long-host-name.of-a-jellyfin.example.com' });
  await signIn(page);
  expect(await overflows(page)).toBe(false);
  await button(page, 'Continue').click();
  await page.getByText('Advanced', { exact: true }).click();
  await button(page, 'Continue').click();
  expect(await overflows(page)).toBe(false);
  await button(page, 'Install').click();
  owpctl.fail();
  await expect(page.locator('#install-error')).toBeVisible();
  expect(await overflows(page)).toBe(false);
  await button(page, 'Try again').click();
  owpctl.succeed();
  await expect(heading(page, 4)).toBeVisible();
  expect(await overflows(page)).toBe(false);
  await button(page, 'Skip for now').click();
  await expect(heading(page, 5)).toBeVisible();
  expect(await overflows(page)).toBe(false);
  await page.getByRole('link', { name: 'Open the dashboard' }).click();
  await expect(page.getByText('All checks passed')).toBeVisible();
  expect(await overflows(page)).toBe(false);
});

// Pictures of the page for review: set CAPTURE_OUT to a folder.
test('captures', async ({ browser }) => {
  const out = process.env.CAPTURE_OUT;
  test.skip(!out, 'CAPTURE_OUT is not set');
  const shot = async (name, width, scene) => {
    const context = await browser.newContext({ viewport: { width, height: 800 }, deviceScaleFactor: 2 });
    const page = await context.newPage();
    await scene(page);
    expect(await overflows(page)).toBe(false);
    await page.screenshot({ path: path.join(out, `${name}.png`), fullPage: true });
    await context.close();
  };
  const checked = async (page) => {
    const owpctl = await atAddresses(page);
    await page.getByLabel('The proxy runs').selectOption('docker');
    await button(page, 'Continue').click();
    await expect(button(page, 'Install')).toBeVisible();
    return owpctl;
  };
  const started = async (page) => {
    const owpctl = await checked(page);
    await button(page, 'Install').click();
    await expect(heading(page, 3)).toBeVisible();
    return owpctl;
  };
  const proxy = async (page) => {
    const owpctl = await started(page);
    owpctl.succeed();
    await page.getByRole('tab', { name: 'nginx' }).click();
    await button(page, 'Check the connection').click();
    await expect(step(page, 4).getByText('ping/pong succeeded')).toBeVisible();
  };
  await shot('step1-desktop', 1100, async (page) => {
    await open(page);
    await signIn(page);
    await expect(button(page, 'Continue')).toBeEnabled();
  });
  await shot('step2-desktop', 1100, checked);
  await shot('step3-desktop', 1100, started);
  await shot('step3-failed-desktop', 1100, async (page) => {
    (await started(page)).fail();
    await expect(page.locator('#install-error')).toBeVisible();
  });
  await shot('step4-desktop', 1100, proxy);
  await shot('step5-desktop', 1100, async (page) => {
    await proxy(page);
    await button(page, 'Continue').click();
    await expect(heading(page, 5)).toBeVisible();
  });
  await shot('dashboard-desktop', 1100, async (page) => {
    await open(page, { configured: true }, '');
    await expect(page.getByText('All checks passed')).toBeVisible();
  });
  await shot('step2-phone', 375, checked);
  await shot('step4-phone', 375, proxy);
});
