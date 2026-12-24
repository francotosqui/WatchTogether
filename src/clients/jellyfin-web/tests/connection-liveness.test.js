const { describe, it, beforeEach, afterEach, mock } = require('node:test');
const assert = require('node:assert/strict');

const OWP = require('./setup.js');
const sockets = [];

class FakeWebSocket {
  static OPEN = 1;
  static CLOSED = 3;

  constructor() {
    this.readyState = 0;
    this.sent = [];
    this.closes = 0;
    sockets.push(this);
  }

  send(data) { this.sent.push(JSON.parse(data)); }

  open() {
    this.readyState = FakeWebSocket.OPEN;
    this.onopen();
  }

  receive(message) {
    this.onmessage?.({ data: JSON.stringify({ ts: Date.now(), server_ts: Date.now(), ...message }) });
  }

  // The close event is delivered by hand: on a dead path it comes late or never.
  close() {
    this.closes++;
    this.readyState = FakeWebSocket.CLOSED;
  }
}

const fakeTarget = () => {
  const listeners = new Map();
  return {
    listeners,
    addEventListener(type, fn) {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener(type, fn) { listeners.get(type)?.delete(fn); },
    emit(type) { for (const fn of listeners.get(type) || []) fn({ type }); },
    count() { return [...listeners.values()].reduce((total, set) => total + set.size, 0); },
  };
};

const windowEvents = fakeTarget();
const documentEvents = fakeTarget();
globalThis.addEventListener = windowEvents.addEventListener;
globalThis.removeEventListener = windowEvents.removeEventListener;
Object.assign(globalThis.document, {
  visibilityState: 'visible',
  addEventListener: documentEvents.addEventListener,
  removeEventListener: documentEvents.removeEventListener,
  getElementById: () => null,
  createElement: () => ({ setAttribute() {}, addEventListener() {} }),
  body: { appendChild() {} },
});
globalThis.WebSocket = FakeWebSocket;
OWP.ui = {
  render() {}, showToast() {}, injectStyles() {}, injectHeaderButtons() {},
  updateRoomListUI() {}, updateParticipantList() {}, renderHomeWatchParties() {},
};
OWP.utils.getVideo = () => null;
OWP.utils.isHomeView = () => false;
OWP.playback = { syncLoop() {}, bindVideo() {} };

require('../ws/send.js');
require('../ws/validation.js');
require('../ws/handlers/room.js');
require('../ws/handlers/sync.js');
require('../ws/handlers/clock.js');
require('../utils/log.js');
require('../ws/connection.js');
require('../app/lifecycle.js');
require('../app/cleanup.js');

const flush = () => new Promise(resolve => setImmediate(resolve));
// One second at a time, so intervals and the timers they start fire in order.
const advance = async (ms) => {
  for (let elapsed = 0; elapsed < ms; elapsed += 1000) {
    mock.timers.tick(Math.min(1000, ms - elapsed));
    await flush();
  }
};
const last = () => sockets.at(-1);
const pong = socket => socket.receive({ type: 'pong', payload: { client_ts: Date.now() } });
const pings = socket => socket.sent.filter(message => message.type === 'ping').length;

const connectAndSettle = async () => {
  OWP.app.init();
  await flush();
  const socket = last();
  socket.open();
  socket.receive({ type: 'auth_success', payload: { user_name: 'Guest' } });
  // Past the fast clock convergence pings, as on a long-lived connection.
  OWP.state.successfulPings = OWP.constants.PING_STABLE_AFTER;
  OWP.actions.schedulePing();
  return socket;
};

// A live server: heartbeat every 20 s, pong to every ping.
const serve = async (socket, ms, { heartbeat = true } = {}) => {
  let answered = pings(socket);
  for (let elapsed = 1000; elapsed <= ms; elapsed += 1000) {
    await advance(1000);
    if (heartbeat && elapsed % 20000 === 0) socket.receive({ type: 'heartbeat', payload: {} });
    while (answered < pings(socket)) { answered++; pong(socket); }
  }
};

const enterRoom = (socket) => {
  Object.assign(OWP.state, { inRoom: true, roomId: 'room-a' });
  return socket;
};

describe('a connection that died without a close', () => {
  beforeEach(() => {
    mock.timers.enable({ apis: ['setTimeout', 'setInterval', 'Date'], now: 1000000 });
    sockets.length = 0;
    Object.assign(OWP.state, OWP.stateFactories.createState(), {
      authToken: 'jwt-token', userName: 'Guest', userId: 'user',
    });
    document.visibilityState = 'visible';
  });

  afterEach(() => {
    OWP.app.cleanup();
    mock.timers.reset();
  });

  it('pings a silent socket, then rejoins the same room through the normal path', async () => {
    const socket = enterRoom(await connectAndSettle());
    const sent = pings(socket);

    await advance(OWP.constants.PING_STABLE_MS * 2);
    assert.equal(pings(socket), sent + 2, 'the regular ping, then the probe');
    assert.equal(socket.closes, 0);

    await advance(OWP.constants.CONNECTION_PROBE_MS + 2000);

    assert.equal(socket.closes, 1);
    assert.equal(OWP.state.desiredRoomId, 'room-a');
    assert.equal(OWP.state.rejoinPending, true);
    assert.equal(sockets.length, 2);
    last().open();
    last().receive({ type: 'auth_success', payload: { user_name: 'Guest' } });
    assert.equal(last().sent.some(message => message.type === 'join_room' && message.room === 'room-a'), true);
  });

  it('keeps a socket that answers the probe', async () => {
    const socket = await connectAndSettle();
    await advance(OWP.constants.PING_STABLE_MS * 2);
    pong(socket);
    await advance(OWP.constants.CONNECTION_PROBE_MS + 2000);

    assert.equal(socket.closes, 0);
    assert.equal(sockets.length, 1);
  });

  it('does not probe while messages keep arriving', async () => {
    const socket = await connectAndSettle();
    const sent = pings(socket);
    await serve(socket, 10 * OWP.constants.PING_STABLE_MS);

    assert.equal(pings(socket), sent + 10);
    assert.equal(socket.closes, 0);
  });

  it('never drops an older server that only sends pongs', async () => {
    const socket = await connectAndSettle();
    const sent = pings(socket);
    await serve(socket, 10 * OWP.constants.PING_STABLE_MS, { heartbeat: false });

    assert.equal(pings(socket), sent + 10);
    assert.equal(sockets.length, 1);
    assert.equal(socket.closes, 0);
  });

  it('does not drop a live socket after the clock jumps an hour', async () => {
    const socket = await connectAndSettle();
    mock.timers.setTime(Date.now() + 3600000);
    await serve(socket, 3 * OWP.constants.PING_STABLE_MS, { heartbeat: false });

    assert.equal(socket.closes, 0);
    assert.equal(sockets.length, 1);
  });

  it('ignores the real close event that arrives after the drop', async () => {
    const socket = await connectAndSettle();
    const lateClose = socket.onclose;
    await advance(OWP.constants.PING_STABLE_MS * 2 + OWP.constants.CONNECTION_PROBE_MS + 2000);
    assert.equal(sockets.length, 2);
    const attempts = OWP.state.reconnectAttempts;

    lateClose({ code: 1006, reason: '', wasClean: false });

    assert.equal(OWP.state.ws, sockets[1]);
    assert.equal(OWP.state.reconnectTimer, null);
    assert.equal(OWP.state.reconnectAttempts, attempts);
  });

  const waitingOnBackoff = async () => {
    const socket = await connectAndSettle();
    OWP.state.reconnectAttempts = 10;
    socket.onclose({ code: 1006, reason: '', wasClean: false });
    assert.notEqual(OWP.state.reconnectTimer, null);
  };

  it('reconnects at once when the browser is back online', async () => {
    await waitingOnBackoff();
    windowEvents.emit('online');
    await flush();

    assert.equal(sockets.length, 2);
    assert.equal(OWP.state.reconnectTimer, null);
    await advance(OWP.constants.RECONNECT_MAX_MS);
    assert.equal(sockets.length, 2);
  });

  it('reconnects at once when the page is shown again, not when it is hidden', async () => {
    await waitingOnBackoff();
    document.visibilityState = 'hidden';
    documentEvents.emit('visibilitychange');
    await flush();
    assert.equal(sockets.length, 1);

    document.visibilityState = 'visible';
    documentEvents.emit('visibilitychange');
    await flush();
    assert.equal(sockets.length, 2);
  });

  it('keeps waiting when reconnection is off or authentication is blocked', async () => {
    await waitingOnBackoff();
    OWP.state.authBlocked = true;
    windowEvents.emit('online');
    OWP.state.authBlocked = false;
    OWP.state.autoReconnect = false;
    windowEvents.emit('online');
    await flush();

    assert.equal(sockets.length, 1);
  });

  it('probes a shown page only when the socket has been quiet', async () => {
    const socket = await connectAndSettle();
    const sent = pings(socket);
    await advance(OWP.constants.CONNECTION_RECENT_MS - 1000);
    documentEvents.emit('visibilitychange');
    assert.equal(pings(socket), sent);

    await advance(2000);
    documentEvents.emit('visibilitychange');
    windowEvents.emit('online');
    assert.equal(pings(socket), sent + 1, 'one probe at a time');

    await advance(OWP.constants.CONNECTION_PROBE_MS);
    assert.equal(socket.closes, 1);
  });

  it('removes its listeners on cleanup and adds them again on the next init', async () => {
    await connectAndSettle();
    assert.equal(windowEvents.count() + documentEvents.count(), 2);
    OWP.app.cleanup();
    assert.equal(windowEvents.count() + documentEvents.count(), 0);
    OWP.app.init();
    assert.equal(windowEvents.count() + documentEvents.count(), 2);
  });

  it('forgets a pending probe on disconnect', async () => {
    const socket = await connectAndSettle();
    await advance(OWP.constants.CONNECTION_RECENT_MS + 1000);
    documentEvents.emit('visibilitychange');
    OWP.actions.disconnect();
    await advance(OWP.constants.CONNECTION_PROBE_MS);

    assert.equal(socket.closes, 1);
    assert.equal(sockets.length, 1);
    assert.equal(OWP.state.probeTimer, null);
  });
});
