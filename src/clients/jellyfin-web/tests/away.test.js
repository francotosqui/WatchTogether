const { describe, it, beforeEach, afterEach } = require('node:test');
const assert = require('node:assert/strict');
const OWP = require('./setup.js');
const { FakeDocument } = require('./fake-dom.js');

globalThis.document = new FakeDocument();
OWP.ui = {};
let lines = [];
OWP.chat = {
  messages: [], unreadCount: 0, markRead: () => {}, renderAllMessages: () => {},
  isChatVisible: () => false, updateBadge: () => {}, clear: () => {}, system: text => lines.push(text)
};
let sent = [];
let player = null;
OWP.actions = { send: (type, payload) => sent.push({ type, payload }) };
OWP.utils.log = () => {};
OWP.utils.getVideo = () => player;
OWP.utils.getPlayingItemId = () => 'a';
require('../ui/indicators.js');
require('../ui/cards.js');
require('../ui/toasts.js');
require('../ui/home.js');
require('./load-panel-views.js');
require('../ui/queue.js');
require('../ui/away.js');
require('../ws/validation.js');
require('../ws/handlers/room.js');
require('../app/queue.js');

const { PANEL_ID } = OWP.constants;
const h = OWP._wsHandlers;
const byId = id => document.getElementById(id);
const strip = () => byId('owp-away');
const button = () => byId('owp-btn-away');
const back = () => byId('owp-away-back');
const titleText = () => strip().querySelector('b').textContent;
const subText = () => strip().querySelector('.owp-queue-sub').textContent;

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
    clientId: 'me',
    isHost: true,
    serverFeatures: ['away', 'media_queue', 'queue_stop'],
    roomMediaId: 'a',
    roomBarSection: '',
    hasTimeSync: true,
    serverOffsetMs: 0
  }, fields);
  OWP.ui.render(true);
};
const me = { client: 'me', name: 'Me' };
const ana = { client: 'ana', name: 'Ana' };
const bob = { client: 'bob', name: 'Bob' };
const carl = { client: 'carl', name: 'Carl' };
const away = (members, returned = null, roomId = OWP.state.roomId) =>
  h.handleAway({ type: 'away', room: roomId, payload: { members, returned } });
// Entering a room starts with the server's first away.
const entered = (members = [], fields = {}) => {
  enterRoom(fields);
  away(members);
};

beforeEach(() => {
  sent = [];
  lines = [];
  player = null;
});
afterEach(() => {
  OWP.timers.clearScope('room');
});

describe('away messages', () => {
  const message = payload => ({ type: 'away', room: 'r', ts: 1, server_ts: 1, payload });
  const valid = value => OWP.wsValidation.validateMessage(value).valid;

  it('accepts members and who returned, for a room', () => {
    assert.equal(valid(message({ members: [], returned: null })), true);
    assert.equal(valid(message({ members: [ana, bob], returned: 'Carl' })), true);
    assert.equal(valid({ ...message({ members: [], returned: null }), room: undefined }), false);
  });

  it('rejects anything else', () => {
    for (const payload of [
      {}, { members: [] }, { returned: null }, { members: {}, returned: null },
      { members: [ana], returned: 1 }, { members: [], returned: null, extra: 1 },
      { members: [{ client: 'a' }], returned: null }, { members: [{ name: 'A' }], returned: null },
      { members: [{ ...ana, extra: 1 }], returned: null }, { members: [null], returned: null },
      { members: Array.from({ length: 101 }, () => ana), returned: null }
    ]) assert.equal(valid(message(payload)), false, JSON.stringify(payload).slice(0, 80));
  });

  it('keeps the list of the current room only, until the room is left', () => {
    enterRoom();
    away([ana], null, 'another-room');
    assert.deepEqual(OWP.state.away, []);
    away([ana]);
    assert.deepEqual(OWP.state.away, [ana]);
    assert.deepEqual(OWP.stateFactories.createRoomState().away, []);
  });

  it('is ignored without the server feature', () => {
    enterRoom({ serverFeatures: [] });
    away([ana]);
    assert.deepEqual(OWP.state.away, []);
    assert.equal(strip(), null);
  });
});

describe('the Be right back button', () => {
  it('sits after the chat, for everyone, only with the server feature', () => {
    for (const fields of [{}, { isHost: false }]) {
      entered([], fields);
      assert.equal(button().previousSibling.id, 'owp-btn-chat');
      assert.equal(button().title, 'Be right back');
      assert.equal(button().getAttribute('aria-label'), 'Be right back');
      assert.equal(button().getAttribute('aria-pressed'), 'false');
    }
    enterRoom({ serverFeatures: ['media_queue'] });
    assert.equal(button(), null);
  });

  it('asks the server and changes only with its answer', () => {
    entered();
    button().click();
    assert.deepEqual(sent, [{ type: 'set_away', payload: { away: true } }]);
    assert.equal(button().getAttribute('aria-pressed'), 'false');
    away([me]);
    assert.equal(button().getAttribute('aria-pressed'), 'true');
    assert.equal(button().title, "I'm back");
    button().click();
    assert.deepEqual(sent.at(-1), { type: 'set_away', payload: { away: false } });
  });
});

describe('the away strip', () => {
  it('tells whoever left that they are waited for, with a way back', () => {
    for (const members of [[me], [ana, me, bob]]) {
      entered(members);
      assert.equal(strip().getAttribute('role'), 'status');
      assert.equal(titleText(), "They're waiting for you");
      assert.equal(subText(), 'The room is paused.');
      assert.equal(back().textContent, "I'm back");
      sent = [];
      back().click();
      assert.deepEqual(sent, [{ type: 'set_away', payload: { away: false } }]);
    }
  });

  it('tells the others who will be right back', () => {
    entered([ana]);
    assert.equal(titleText(), 'Ana will be right back');
    assert.equal(subText(), 'The room is waiting, paused. Press play to go on without waiting.');
    assert.equal(back(), null);
    away([ana, bob]);
    assert.equal(titleText(), 'Ana and Bob will be right back');
    away([ana, bob, carl]);
    assert.equal(titleText(), '3 people will be right back');
    away([]);
    assert.equal(strip(), null);
  });

  it('is not redrawn without a change and keeps the focus of I\'m back', () => {
    entered([me]);
    const first = strip();
    OWP.ui.updateAway();
    assert.equal(strip(), first);
    back().focus();
    away([me, ana]);
    assert.equal(strip(), first);
    OWP.ui.render(true);
    OWP.ui.updateAway();
    assert.equal(document.querySelectorAll('#owp-away').length, 1);
  });

  it('stays, under the bar or over the video, as the panel closes', () => {
    entered([ana]);
    assert.equal(strip().classList.contains('owp-queue-float'), false);
    byId(PANEL_ID).classList.add('hide');
    OWP.ui.updateAway();
    assert.equal(strip().classList.contains('owp-queue-float'), true);
    assert.equal(strip().parentNode, document.body);
    byId(PANEL_ID).classList.remove('hide');
    OWP.ui.updateAway();
    assert.equal(strip().classList.contains('owp-queue-float'), false);
  });

  it('goes with the room', () => {
    entered([ana]);
    byId(PANEL_ID).classList.add('hide');
    OWP.ui.updateAway();
    Object.assign(OWP.state, OWP.stateFactories.createRoomState());
    OWP.ui.render();
    assert.equal(strip(), null);
    assert.equal(button(), null);
  });

  it('comes before the up-next countdown, the end of the room and the start label', () => {
    const items = ['a', 'b'].map(id => ({ id, title: id }));
    entered([], { queueItems: items, queueReceived: true });
    OWP.state.queueCountdownUntil = Date.now() + 5000;
    OWP.ui.updateQueue();
    assert.notEqual(byId('owp-queue-next'), null);
    away([ana]);
    assert.equal(byId('owp-queue-next'), null);
    away([]);
    assert.notEqual(byId('owp-queue-next'), null);

    player = { paused: true, currentTime: 99, duration: 100 };
    OWP.state.queueStop = true;
    OWP.ui.updateQueue();
    assert.notEqual(byId('owp-queue-end'), null);
    away([ana]);
    assert.equal(byId('owp-queue-end'), null);

    byId(PANEL_ID).classList.add('hide');
    OWP.state.startPhase = 'waiting';
    OWP.ui.updateStartLabel();
    assert.equal(byId('owp-start-float'), null);
    away([]);
    assert.notEqual(byId('owp-start-float'), null);
    OWP.state.startPhase = 'idle';
    OWP.ui.updateStartLabel();
  });
});

describe('away: People and chat', () => {
  it('shows Be right back instead of the status of whoever is away', () => {
    entered([], {
      roomBarSection: 'people',
      participants: [
        { id: 'me', name: 'Me', status: 'in_sync' },
        { id: 'ana', name: 'Ana', status: 'in_sync' }
      ]
    });
    away([ana]);
    const statuses = document.querySelectorAll('.owp-participant-status');
    assert.deepEqual(statuses.map(node => node.textContent), ['In sync', 'Be right back']);
    assert.equal(statuses[1].classList.contains('warn'), true);
    away([]);
    assert.equal(document.querySelectorAll('.owp-participant-status')[1].textContent, 'In sync');
  });

  it('says who leaves and who returns, but nothing on entering', () => {
    entered([ana]);
    assert.deepEqual(lines, []);
    away([ana, bob]);
    assert.deepEqual(lines, ['Bob will be right back']);
    away([bob], 'Ana');
    assert.deepEqual(lines.slice(1), ['Ana is back']);
    // Someone else played: the room stops waiting, and nobody "returned".
    away([]);
    assert.equal(lines.length, 2);
  });
});
