const { test, expect } = require('@playwright/test');
const net = require('node:net');
const helpers = require('./helpers');

// Some proxies (Cloudflare among them) answer the server's WebSocket pings for
// the browser and keep the upstream connection open after the browser's side
// is gone. This one does the same, so a cut leaves the server a connection
// that still looks healthy.
async function startProxy() {
  const live = [];
  const upstreams = new Set();
  const pong = Buffer.from([0x8a, 0x80, 0, 0, 0, 0]);
  const server = net.createServer(browser => {
    const upstream = net.connect(3000, '127.0.0.1');
    const link = { browser, upstream, cut: false };
    live.push(link);
    upstreams.add(upstream);
    let pending = Buffer.alloc(0);
    let upgraded = false;
    browser.on('data', data => { if (!link.frozen) upstream.write(data); });
    browser.on('error', () => {});
    upstream.on('error', () => {});
    browser.on('close', () => { if (!link.cut) upstream.destroy(); });
    upstream.on('close', () => { upstreams.delete(upstream); if (!link.frozen) browser.destroy(); });
    upstream.on('data', data => {
      pending = Buffer.concat([pending, data]);
      if (!upgraded) {
        const end = pending.indexOf('\r\n\r\n');
        if (end < 0) return;
        browser.write(pending.subarray(0, end + 4));
        pending = pending.subarray(end + 4);
        upgraded = true;
      }
      while (pending.length >= 2) {
        let length = pending[1] & 127;
        let header = 2;
        if (length === 126) {
          if (pending.length < 4) return;
          length = pending.readUInt16BE(2);
          header = 4;
        } else if (length === 127) {
          if (pending.length < 10) return;
          length = Number(pending.readBigUInt64BE(2));
          header = 10;
        }
        if (pending.length < header + length) return;
        const frame = pending.subarray(0, header + length);
        pending = pending.subarray(header + length);
        if ((frame[0] & 15) === 9) {
          upstream.write(pong);
        } else if (!link.cut && !link.frozen) browser.write(frame);
      }
    });
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    port: server.address().port,
    cut() {
      const link = live.at(-1);
      link.cut = true;
      link.browser.destroy();
      return link;
    },
    // The path dies without telling anyone: both sides stay open, nothing
    // gets through.
    freeze() {
      const link = live.at(-1);
      link.frozen = true;
      return link;
    },
    upstreamOpen: link => upstreams.has(link.upstream),
    close() {
      live.forEach(link => link.browser.destroy());
      upstreams.forEach(upstream => upstream.destroy());
      server.close();
    },
  };
}

test.describe('behind a proxy that answers pings for the browser', () => {
  let contexts;
  let proxies;
  let host;
  let guest;

  test.beforeEach(async ({ browser }) => {
    contexts = [await browser.newContext(), await browser.newContext()];
    proxies = [await startProxy(), await startProxy()];
    [host, guest] = await Promise.all(contexts.map(async (context, index) => {
      const page = await context.newPage();
      await page.addInitScript(port => {
        const Native = window.WebSocket;
        window.WebSocket = class extends Native {
          constructor(url, ...rest) {
            super(String(url).replace(/^ws:\/\/[^/]+:3000\//, `ws://127.0.0.1:${port}/`), ...rest);
          }
        };
      }, proxies[index].port);
      return page;
    }));
    await helpers.login(host, helpers.HOST_USER);
    await helpers.login(guest, helpers.GUEST_USER);
    await helpers.startPlayback(host, await helpers.findMovieId(host, 'Wing It!'));
    await helpers.waitForSettled(host);
    await helpers.createRoom(host);
    await helpers.joinRoomFromHomeCard(guest, (await helpers.owpState(host)).roomId);
    await helpers.expectParticipants(host, 2);
    await helpers.waitForSettled(guest);
  });

  test.afterEach(async () => {
    await helpers.leaveIfInRoom(host);
    await Promise.all(contexts.map(context => context.close()));
    proxies.forEach(proxy => proxy.close());
  });

  async function reconnected(page, previousId) {
    await expect.poll(async () => {
      const state = await helpers.owpState(page);
      return state.wsState === 1 && state.inRoom && state.clientId !== previousId;
    }, { timeout: 30_000 }).toBe(true);
  }

  const names = async page => (await helpers.owpState(page)).participants.map(person => person.name).sort();

  test('a guest whose connection is cut comes back once', async () => {
    const before = await helpers.owpState(guest);
    const old = proxies[1].cut();
    await reconnected(guest, before.clientId);

    await expect.poll(() => names(host)).toEqual([helpers.GUEST_USER, helpers.HOST_USER]);
    await expect.poll(async () => (await helpers.owpState(host)).participants.some(person => person.client_id === before.clientId)).toBe(false);
    await expect.poll(() => proxies[1].upstreamOpen(old)).toBe(false);
  });

  test('a host whose connection is cut comes back once and is still the host', async () => {
    const before = await helpers.owpState(host);
    const old = proxies[0].cut();
    await reconnected(host, before.clientId);

    await expect.poll(() => names(guest)).toEqual([helpers.GUEST_USER, helpers.HOST_USER]);
    await expect.poll(async () => (await helpers.owpState(host)).isHost).toBe(true);
    await expect.poll(() => proxies[0].upstreamOpen(old)).toBe(false);
  });

  test('a guest whose connection dies in silence notices and comes back', async () => {
    test.setTimeout(240_000);
    const before = await helpers.owpState(guest);
    proxies[1].freeze();
    await expect.poll(async () => {
      const state = await helpers.owpState(guest);
      return state.wsState === 1 && state.inRoom && state.clientId !== before.clientId;
    }, { timeout: 100_000, intervals: [1000] }).toBe(true);
    await expect.poll(() => names(host)).toEqual([helpers.GUEST_USER, helpers.HOST_USER]);
  });

  test('a guest who never comes back leaves the room', async () => {
    test.setTimeout(240_000);
    await guest.evaluate(() => { window.OpenWatchParty.state.autoReconnect = false; });
    const old = proxies[1].cut();
    expect(proxies[1].upstreamOpen(old)).toBe(true);
    await expect.poll(() => names(host), { timeout: 120_000, intervals: [1000] }).toEqual([helpers.HOST_USER]);
  });
});
