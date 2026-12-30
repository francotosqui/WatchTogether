const { describe, it, beforeEach, afterEach } = require('node:test');
const assert = require('node:assert/strict');
const OWP = require('./setup.js');
const { FakeDocument } = require('./fake-dom.js');

globalThis.document = new FakeDocument();
OWP.ui = {};
OWP.chat = { messages: [], unreadCount: 0, markRead: () => {}, renderAllMessages: () => {}, isChatVisible: () => false, updateBadge: () => {} };
let sent = [];
let playing = '';
let player = null;
OWP.actions = { send: (type, payload) => sent.push({ type, payload }) };
OWP.utils.log = () => {};
OWP.utils.getVideo = () => player;
OWP.utils.getPlayingItemId = () => playing;
OWP.utils.isSeeking = () => false;
OWP.utils.isVideoReady = () => true;
require('../ui/indicators.js');
require('../ui/cards.js');
require('../ui/toasts.js');
require('../ui/home.js');
require('./load-panel-views.js');
require('../ui/queue.js');
require('../ws/validation.js');
require('../ws/handlers/room.js');
require('../app/queue.js');
require('../playback/bind.js');

const { PANEL_ID, QUEUE_STOP_MARGIN_S } = OWP.constants;
const h = OWP._wsHandlers;
const item = id => ({ id, title: `Episode ${id}` });
const byId = id => document.getElementById(id);
const section = () => byId('owp-queue-section');
const toggle = () => byId('owp-queue-stop');
const endStrip = () => byId('owp-queue-end');
const countdowns = () => sent.filter(message => message.type === 'queue_countdown').map(message => message.payload.start);

const video = (currentTime, { paused = false, duration = 100 } = {}) => {
  const fake = { currentTime, paused, duration, pauses: 0 };
  fake.pause = () => { fake.pauses++; fake.paused = true; };
  return fake;
};

let room = 0;
const enterRoom = (fields = {}) => {
  document.body.replaceChildren();
  const element = document.createElement('div');
  element.id = PANEL_ID;
  document.body.appendChild(element);
  Object.assign(OWP.state, OWP.stateFactories.createRoomState(), {
    inRoom: true,
    roomId: `room-${++room}`,
    roomName: 'Room',
    clientId: 'host',
    isHost: true,
    serverFeatures: ['media_queue', 'queue_stop'],
    roomMediaId: 'a',
    queueItems: ['a', 'b', 'c'].map(item),
    queueReceived: true,
    roomBarSection: '',
    hasTimeSync: true,
    serverOffsetMs: 0,
    pendingPlayUntil: 0
  }, fields);
  playing = OWP.state.roomMediaId;
  OWP.ui.render(true);
};
const guest = { isHost: false, clientId: 'guest' };
const queueStop = (stop, roomId = OWP.state.roomId) => h.handleQueueStop({ type: 'queue_stop', room: roomId, payload: { stop } });

beforeEach(() => {
  sent = [];
  player = null;
});
afterEach(() => {
  OWP.timers.clearScope('room');
  OWP.timers.clearScope('video');
});

describe('queue_stop messages', () => {
  const message = payload => ({ type: 'queue_stop', room: 'r', ts: 1, server_ts: 1, payload });

  it('accepts only a boolean stop for a room', () => {
    const valid = value => OWP.wsValidation.validateMessage(value).valid;
    assert.equal(valid(message({ stop: true })), true);
    assert.equal(valid(message({ stop: false })), true);
    assert.equal(valid(message({ stop: 'true' })), false);
    assert.equal(valid(message({})), false);
    assert.equal(valid(message({ stop: true, extra: 1 })), false);
    assert.equal(valid({ ...message({ stop: true }), room: undefined }), false);
  });

  it('keeps the mark of the current room only, until the room is reset', () => {
    enterRoom();
    queueStop(true, 'another-room');
    assert.equal(OWP.state.queueStop, false);
    queueStop(true);
    assert.equal(OWP.state.queueStop, true);
    OWP.queue.resetRoom();
    assert.equal(OWP.state.queueStop, false);
  });
});

describe('finish after this one: the queue section', () => {
  it('gives the host and the Administrator a switch that asks the server', () => {
    for (const fields of [{}, { ...guest, isAdministrator: true }]) {
      sent = [];
      enterRoom(fields);
      assert.equal(toggle().getAttribute('role'), 'switch');
      assert.equal(toggle().getAttribute('aria-checked'), 'false');
      assert.equal(toggle().getAttribute('aria-label'), 'Finish after this one');
      toggle().click();
      assert.deepEqual(sent, [{ type: 'set_queue_stop', payload: { stop: true } }]);
      assert.equal(toggle().getAttribute('aria-checked'), 'false');
      toggle().focus();
      queueStop(true);
      assert.equal(toggle().getAttribute('aria-checked'), 'true');
      assert.equal(document.activeElement, toggle());
      toggle().click();
      assert.deepEqual(sent.at(-1), { type: 'set_queue_stop', payload: { stop: false } });
    }
  });

  it('has no switch without the server feature or with an empty queue', () => {
    enterRoom({ serverFeatures: ['media_queue'] });
    assert.equal(toggle(), null);
    enterRoom({ queueItems: [] });
    assert.equal(toggle(), null);
  });

  it('tells the others only while it is on', () => {
    enterRoom({ ...guest, roomPermissions: { seek: false, change_media: true, edit_queue: true } });
    assert.equal(section().querySelector('.owp-perm'), null);
    queueStop(true);
    assert.equal(toggle(), null);
    assert.equal(section().querySelector('.owp-perm-label').textContent, 'Finish after this one');
    assert.equal(section().querySelector('.owp-perm-value').textContent, 'Yes');
    queueStop(false);
    assert.equal(section().querySelector('.owp-perm'), null);
  });

  it('marks the item as the last one and dims the ones after it', () => {
    enterRoom();
    const rows = () => section().querySelectorAll('.owp-queue-item');
    const label = () => section().querySelector('.owp-queue-now').textContent;
    assert.equal(label(), 'Watching');
    queueStop(true);
    assert.equal(label(), 'Last one');
    assert.deepEqual(rows().map(row => row.classList.contains('later')), [false, true, true]);
    assert.ok(rows()[1].querySelectorAll('button').length > 0);
    queueStop(false);
    assert.equal(label(), 'Watching');
  });
});

describe('finish after this one: the host pauses before the end', () => {
  const marked = (fields = {}) => enterRoom({ queueStop: true, ...fields });

  it('pauses instead of asking for the countdown', () => {
    marked();
    player = video(90);
    OWP.queue.onVideoTime(player);
    assert.equal(player.pauses, 0);
    player.currentTime = 100 - QUEUE_STOP_MARGIN_S;
    OWP.queue.onVideoTime(player);
    assert.equal(player.pauses, 1);
    player.paused = false;
    OWP.queue.onVideoTime(player);
    assert.equal(player.pauses, 2);
    assert.deepEqual(countdowns(), []);
  });

  it('pauses on the last item of the queue too', () => {
    marked({ roomMediaId: 'c' });
    player = video(99);
    OWP.queue.onVideoTime(player);
    assert.equal(player.pauses, 1);
  });

  it('leaves the video alone without a finite duration, during a room command or as a guest', () => {
    marked();
    player = video(99, { duration: NaN });
    OWP.queue.onVideoTime(player);
    player = video(99, { duration: Infinity });
    OWP.queue.onVideoTime(player);
    OWP.state.pendingPlayUntil = Date.now() + 5000;
    player = video(99);
    OWP.queue.onVideoTime(player);
    assert.equal(player.pauses, 0);
    marked(guest);
    player = video(99);
    OWP.queue.onVideoTime(player);
    assert.equal(player.pauses, 0);
  });

  it('asks for the countdown again once the mark is off', () => {
    enterRoom({ roomId: 'countdown-again' });
    player = video(90);
    OWP.queue.onVideoTime(player);
    assert.deepEqual(countdowns(), [true]);
    queueStop(true);
    assert.deepEqual(countdowns(), [true]);
    queueStop(false);
    assert.deepEqual(countdowns(), [true, true]);
  });
});

describe('finish after this one: a play at the end', () => {
  const hold = (currentTime, fields = {}, options = {}) => {
    enterRoom({ queueStop: true, ...fields });
    const at = video(currentTime, options);
    return { held: OWP.queue.holdAtEnd(at), paused: at.paused };
  };

  it('is paused again for the host and for a guest', () => {
    for (const fields of [{}, guest]) {
      assert.deepEqual(hold(100 - QUEUE_STOP_MARGIN_S, fields), { held: true, paused: true });
      assert.deepEqual(hold(99.9, fields), { held: true, paused: true });
    }
  });

  it('goes on before the end, without the mark, with another item or no duration', () => {
    const goesOn = { held: false, paused: false };
    assert.deepEqual(hold(90), goesOn);
    assert.deepEqual(hold(99, { queueStop: false }), goesOn);
    assert.deepEqual(hold(99, {}, { duration: NaN }), goesOn);
    enterRoom({ queueStop: true });
    playing = 'another';
    assert.equal(OWP.queue.holdAtEnd(video(99)), false);
  });
});

describe('finish after this one: the end strip', () => {
  const ended = (fields = {}, at = video(98, { paused: true })) => {
    enterRoom(fields);
    player = at;
    queueStop(true);
  };
  const buttons = () => endStrip().querySelectorAll('button');

  it('offers one more to whoever may advance, and explains it to the rest', () => {
    for (const fields of [{}, { ...guest, isAdministrator: true },
      { ...guest, roomPermissions: { seek: false, change_media: true, edit_queue: false } }]) {
      const advanced = [];
      const advance = OWP.queue.advance;
      OWP.queue.advance = id => advanced.push(id);
      ended(fields);
      assert.equal(endStrip().getAttribute('role'), 'status');
      assert.equal(endStrip().textContent, "That's it for todayPlay one more");
      buttons()[0].click();
      assert.deepEqual(advanced, ['b']);
      OWP.queue.advance = advance;
    }
    ended(guest);
    assert.equal(buttons().length, 0);
    assert.equal(endStrip().querySelector('.owp-queue-sub').textContent, 'If you want to keep going, the host can play one more.');
  });

  it('shows the text alone without a next item', () => {
    for (const fields of [{ roomMediaId: 'c' }, { ...guest, roomMediaId: 'c' }]) {
      ended(fields);
      assert.equal(endStrip().textContent, "That's it for today");
    }
  });

  it('shows only for the room item paused at its end', () => {
    ended({}, video(98));
    assert.equal(endStrip(), null);
    ended({}, video(94, { paused: true }));
    assert.equal(endStrip(), null);
    ended({}, video(98, { paused: true, duration: NaN }));
    assert.equal(endStrip(), null);
    ended();
    playing = 'b';
    OWP.ui.updateQueueEnd();
    assert.equal(endStrip(), null);
  });

  it('follows the video, the mark, the role and leaving the room', () => {
    ended(guest);
    const strip = endStrip();
    OWP.ui.updateQueueEnd();
    assert.equal(endStrip(), strip);
    player.paused = false;
    OWP.ui.updateQueueEnd();
    assert.equal(endStrip(), null);
    player.paused = true;
    OWP.ui.updateQueueEnd();
    assert.equal(buttons().length, 0);
    OWP.state.isHost = true;
    OWP.ui.updateQueue();
    assert.equal(buttons().length, 1);
    queueStop(false);
    assert.equal(endStrip(), null);
    queueStop(true);
    OWP.state.inRoom = false;
    OWP.ui.updateQueue();
    assert.equal(endStrip(), null);
  });

  it('moves between the bar and the video as the panel closes', () => {
    ended();
    assert.equal(endStrip().classList.contains('owp-queue-float'), false);
    byId(PANEL_ID).classList.add('hide');
    OWP.ui.updateQueueEnd();
    assert.equal(endStrip().classList.contains('owp-queue-float'), true);
    assert.equal(endStrip().parentNode, document.body);
  });

  it('never shows together with the up-next countdown', () => {
    ended();
    OWP.state.queueCountdownUntil = Date.now() + 5000;
    OWP.ui.updateQueue();
    assert.equal(byId('owp-queue-next'), null);
    assert.notEqual(endStrip(), null);
    queueStop(false);
    assert.notEqual(byId('owp-queue-next'), null);
    assert.equal(endStrip(), null);
  });
});

describe('finish after this one: the video events', () => {
  it('pauses the room through the pause event and shows the strip', () => {
    enterRoom({ queueStop: true });
    const listeners = new Map();
    player = Object.assign(video(99), {
      readyState: 4,
      seeking: false,
      playbackRate: 1,
      addEventListener: (type, listener) => listeners.set(type, listener),
      removeEventListener: () => {}
    });
    player.pause = () => {
      player.paused = true;
      listeners.get('pause')();
    };
    OWP.state.bound = false;
    OWP.playback.bindVideo();
    listeners.get('timeupdate')();
    assert.equal(player.paused, true);
    assert.deepEqual(sent.filter(message => message.type === 'player_event').map(message => message.payload.action), ['pause']);
    assert.notEqual(endStrip(), null);
    // Pressing play there doesn't move the video on, nor tell the room.
    player.paused = false;
    listeners.get('play')();
    assert.equal(player.paused, true);
    assert.equal(sent.some(message => message.payload?.action === 'play'), false);
    assert.notEqual(endStrip(), null);
    // Back before the end, it plays on.
    player.currentTime = 50;
    player.paused = false;
    listeners.get('play')();
    assert.equal(player.paused, false);
    assert.equal(endStrip(), null);
  });
});
