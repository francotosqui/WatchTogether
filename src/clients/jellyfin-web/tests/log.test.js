const assert = require('node:assert/strict');
const { afterEach, beforeEach, describe, it, mock } = require('node:test');

// The server closes a connection that sends more than 30 messages in a second.
const SERVER_LIMIT = 30;
let OWP;
let sent;
let now;
let timers;

const advance = (ms) => {
  const end = now + ms;
  for (;;) {
    const due = [...timers].filter(([, timer]) => timer.at <= end).sort((a, b) => a[1].at - b[1].at)[0];
    if (!due) break;
    timers.delete(due[0]);
    now = Math.max(now, due[1].at);
    due[1].callback();
  }
  now = end;
};
const messages = () => sent.map(entry => entry.message.payload.message);
const mostInASecond = () => Math.max(0, ...sent.map(({ at }) => sent.filter(other => other.at >= at && other.at < at + 1000).length));

describe('client diagnostics', () => {
  beforeEach(() => {
    now = 1_000_000;
    sent = [];
    timers = new Map();
    let handle = 0;
    globalThis.window = {
      location: { protocol: 'http:', hostname: 'localhost' },
      setTimeout: (callback, delay) => { timers.set(++handle, { callback, at: now + delay }); return handle; },
      clearTimeout: id => timers.delete(id),
      setInterval: () => 0,
      clearInterval: () => {}
    };
    for (const file of ['../state.js', '../utils/log.js']) {
      delete require.cache[require.resolve(file)];
      require(file);
    }
    OWP = window.OpenWatchParty;
    OWP.utils.nowMs = () => now;
    OWP.state.ws = { readyState: 1, send: raw => sent.push({ at: now, message: JSON.parse(raw) }) };
    mock.method(console, 'log', () => {});
  });

  afterEach(() => mock.restoreAll());

  it('sends a lone entry at once', () => {
    OWP.utils.log('HOST', { action: 'seek' });
    assert.deepEqual(messages(), ['action=seek']);
    assert.equal(sent[0].message.payload.category, 'HOST');
  });

  it('spreads a burst of entries, keeping all of them in order', () => {
    const expected = [];
    for (let i = 0; i < 40; i++) {
      OWP.utils.log('VIDEO', { n: i });
      expected.push(`n=${i}`);
      advance(40);
    }
    advance(20_000);
    assert.deepEqual(messages(), expected);
    assert.ok(mostInASecond() <= SERVER_LIMIT / 3, `${mostInASecond()} entries in a second`);
  });

  it('spreads the entries kept while disconnected', () => {
    const socket = OWP.state.ws;
    OWP.state.ws = null;
    for (let i = 0; i < 60; i++) OWP.utils.log('SYNC', { n: i });
    OWP.state.ws = socket;
    OWP.utils.flushLogBuffer();
    advance(30_000);
    assert.equal(sent.length, 60);
    assert.ok(mostInASecond() <= SERVER_LIMIT / 3, `${mostInASecond()} entries in a second`);
  });

  it('goes on after the connection drops with entries waiting', () => {
    const socket = OWP.state.ws;
    for (let i = 0; i < 20; i++) OWP.utils.log('VIDEO', { n: i });
    OWP.state.ws = null;
    OWP.timers.clearAll();
    advance(10_000);
    OWP.state.ws = socket;
    OWP.utils.flushLogBuffer();
    advance(10_000);
    assert.equal(sent.length, 20);
  });
});
