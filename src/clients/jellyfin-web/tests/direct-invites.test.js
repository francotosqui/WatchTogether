const { describe, it, beforeEach, afterEach } = require('node:test');
const assert = require('node:assert/strict');
const OWP = require('./setup.js');
const { FakeDocument } = require('./fake-dom.js');

globalThis.document = new FakeDocument();
const storage = new Map();
let storageBroken = false;
globalThis.localStorage = {
  getItem: key => { if (storageBroken) throw new Error('blocked'); return storage.get(key) ?? null; },
  setItem: (key, value) => { if (storageBroken) throw new Error('blocked'); storage.set(key, String(value)); }
};
let onStorage = null;
globalThis.addEventListener = (type, listener) => { if (type === 'storage') onStorage = listener; };
const sockets = [];
globalThis.WebSocket = class {
  static OPEN = 1;
  static CLOSED = 3;
  constructor() { this.readyState = 1; this.sent = []; sockets.push(this); }
  send(data) { this.sent.push(JSON.parse(data)); }
  close() { this.readyState = 3; }
};

OWP.ui = {};
OWP.chat = {
  messages: [], unreadCount: 0, markRead: () => {}, renderAllMessages: () => {},
  isChatVisible: () => false, updateBadge: () => {}, clear: () => {}, system: () => {}
};
OWP.utils.log = () => {};
OWP.utils.getVideo = () => null;
OWP.utils.getPlayingItemId = () => '';
require('../ui/indicators.js');
require('../ui/cards.js');
require('../ui/toasts.js');
require('../ui/home.js');
require('./load-panel-views.js');
require('../ui/queue.js');
require('../ui/away.js');
require('../ui/direct-invites.js');
require('../ws/send.js');
require('../ws/validation.js');
require('../ws/handlers/room.js');
require('../ws/handlers/sync.js');
require('../ws/connection.js');
require('../app/queue.js');
require('../app/direct-invites.js');

const { PANEL_ID } = OWP.constants;
const h = OWP._wsHandlers;
const invites = OWP.directInvites;
const byId = id => document.getElementById(id);
const card = () => byId('owp-invite-card');
const section = () => byId('owp-invite-section');
const share = () => byId('owp-btn-invite');
const cardText = () => [card().querySelector('.owp-queue-sub').textContent, card().querySelector('b').textContent];
const rows = () => section().querySelectorAll('.owp-participant');
const ITEM = 'a'.repeat(32);

let socket;
let toasts;
let announced;
let items;
let copies;
const sent = type => socket.sent.filter(message => message.type === type);
// Lets the title lookup's promises run; setImmediate is not mocked.
const settle = () => new Promise(resolve => setImmediate(resolve));

const createPanel = () => {
  document.body.replaceChildren();
  const element = document.createElement('div');
  element.id = PANEL_ID;
  document.body.appendChild(element);
};
const connectFake = () => {
  socket = new globalThis.WebSocket();
  Object.assign(OWP.state, { ws: socket, connectionPhase: 'authenticated', clientId: 'me', userId: 'u1' });
};
const reset = (fields = {}) => {
  createPanel();
  Object.assign(OWP.state, OWP.stateFactories.createRoomState(), {
    invitations: [], acceptingInviteId: '', invitedRoomId: '', roomBarSection: '',
    serverFeatures: ['direct_invites'], rooms: [], ...fields
  });
};
const enterRoom = (fields = {}) => {
  reset({ inRoom: true, roomId: 'mine', roomName: 'Room', isHost: true, ...fields });
  OWP.ui.render(true);
};
const invitation = (payload = {}, room = 'other') => h.handleRoomInvite({
  type: 'room_invite', room,
  payload: { id: 'i1', room_name: "Ana's room", from: 'Ana', from_user_id: 'ana', media_id: ITEM, expires_in_ms: 120000, ...payload }
});
const closed = (id, join = false, room = 'other') => h.handleInviteClosed({ type: 'invite_closed', room, payload: { id, join } });
const error = code => h.handleError({ type: 'error', payload: { code, message: 'server text' } });
const user = (user_id, name, status = null, can_invite = true) => ({ user_id, name, status, can_invite });
const invitable = (users, room = 'mine') => h.handleInvitable({ type: 'invitable', room, payload: { users } });

beforeEach(t => {
  t.mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
  storage.clear();
  storageBroken = false;
  toasts = [];
  announced = [];
  copies = 0;
  items = { [ITEM]: { Name: 'Wing It!', Type: 'Movie' } };
  globalThis.ApiClient = {
    getCurrentUserId: () => 'u1',
    getItem: async (userId, id) => { if (!items[id]) throw new Error('not found'); return items[id]; }
  };
  OWP.ui.showToast = message => toasts.push(message);
  OWP.ui._panelViews.announce = text => announced.push(text);
  OWP.actions.copyInviteLink = () => { copies++; };
  connectFake();
  reset();
});
afterEach(() => {
  OWP.timers.clearAll();
  OWP.state.inviteListTimer = null;
});

describe('direct invitation messages', () => {
  const message = (type, payload) => ({ type, room: 'r', payload, ts: 1, server_ts: 1 });
  const valid = value => OWP.wsValidation.validateMessage(value).valid;
  const invite = { id: 'i', room_name: 'R', from: 'A', from_user_id: 'u', media_id: null, expires_in_ms: 1000 };

  it('accepts the three messages, for a room', () => {
    assert.equal(valid(message('invitable', { users: [user('u', 'A'), user('v', 'B', 'invited', false), user('w', 'C', 'declined')] })), true);
    assert.equal(valid(message('room_invite', invite)), true);
    assert.equal(valid(message('invite_closed', { id: 'i', join: true })), true);
    for (const [type, payload] of [['invitable', { users: [] }], ['room_invite', invite], ['invite_closed', { id: 'i', join: false }]]) {
      assert.equal(valid({ ...message(type, payload), room: undefined }), false, type);
    }
  });

  it('rejects anything else', () => {
    const bad = [
      ['invitable', {}], ['invitable', { users: {} }], ['invitable', { users: [], extra: 1 }],
      ['invitable', { users: [{ ...user('u', 'A'), extra: 1 }] }], ['invitable', { users: [user('u', 'A', 'other')] }],
      ['invitable', { users: [{ user_id: 'u', name: 'A', status: null }] }],
      ['invitable', { users: Array.from({ length: 101 }, () => user('u', 'A')) }],
      ['room_invite', { ...invite, extra: 1 }], ['room_invite', { ...invite, id: '' }],
      ['room_invite', { ...invite, media_id: undefined }], ['room_invite', { ...invite, from: 1 }],
      ['room_invite', { ...invite, expires_in_ms: -1 }], ['room_invite', { ...invite, expires_in_ms: 1e9 }],
      ['invite_closed', { id: 'i' }], ['invite_closed', { id: 'i', join: 1 }], ['invite_closed', { id: 'i', join: true, extra: 1 }]
    ];
    for (const [type, payload] of bad) assert.equal(valid(message(type, payload)), false, JSON.stringify(payload).slice(0, 90));
  });

  it('reach the client while it is in another room, and go with the connection', async () => {
    enterRoom();
    Object.assign(OWP.state, { ws: null, authToken: 'token', isConnecting: false });
    OWP.actions.ensureTokenRefresh = () => true;
    await OWP.actions.connect();
    socket = sockets.at(-1);
    const receive = (type, payload) => socket.onmessage({ data: JSON.stringify({ type, room: 'other', payload, ts: 1, server_ts: 1 }) });
    receive('room_invite', invite);
    assert.ok(card());
    receive('invite_closed', { id: 'i', join: false });
    assert.equal(card(), null);
    receive('room_invite', invite);
    OWP.state.autoReconnect = false;
    socket.onclose({ code: 1006 });
    assert.equal(card(), null);
    assert.deepEqual(OWP.state.invitations, []);
  });
});

describe('the Share drop-down', () => {
  it('keeps copying at once without the server feature', () => {
    enterRoom({ serverFeatures: [] });
    share().click();
    assert.equal(copies, 1);
    assert.equal(share().getAttribute('aria-controls'), null);
    assert.equal(section(), null);
    enterRoom({ serverFeatures: [], isHost: false, isAdministrator: true });
    assert.equal(share(), null);
  });

  it('opens with the link and who is online, asking every five seconds', t => {
    enterRoom();
    share().click();
    assert.equal(share().getAttribute('aria-expanded'), 'true');
    assert.equal(section().hidden, false);
    assert.equal(copies, 0);
    assert.equal(sent('list_invitable').length, 1);
    assert.equal(rows().length, 0);
    assert.equal(section().querySelector('.owp-perm-label').textContent, 'Room link');
    byId('owp-invite-copy').click();
    assert.equal(copies, 1);

    t.mock.timers.tick(5000);
    assert.equal(sent('list_invitable').length, 2);
    byId(PANEL_ID).classList.add('hide');
    t.mock.timers.tick(5000);
    assert.equal(sent('list_invitable').length, 2);
    byId(PANEL_ID).classList.remove('hide');
    t.mock.timers.tick(1000);
    assert.equal(sent('list_invitable').length, 3);

    share().click();
    t.mock.timers.tick(20000);
    assert.equal(sent('list_invitable').length, 3);
    share().click();
    assert.equal(sent('list_invitable').length, 4);
  });

  it('asks again when someone joins or leaves, only while it is open', () => {
    enterRoom();
    const joined = () => h.handleParticipantsUpdate({ payload: { participant_count: 2 } });
    joined();
    assert.equal(sent('list_invitable').length, 0);
    share().click();
    joined();
    h.handleClientLeft({ client: 'ana', payload: { participant_count: 1 } });
    assert.equal(sent('list_invitable').length, 3);
  });

  it('lists people with their state and invites them', () => {
    enterRoom();
    share().click();
    invitable([user('u2', 'Bea'), user('u3', 'Cid', 'invited', false), user('u4', 'Dan', 'declined', false)]);
    assert.deepEqual(rows().map(row => row.querySelector('.owp-participant-name').textContent), ['Bea', 'Cid', 'Dan']);
    assert.deepEqual(rows().map(row => row.querySelector('.owp-participant-status')?.textContent), [undefined, 'Invitation sent', 'Said not now']);
    const buttons = rows().map(row => row.querySelector('button'));
    assert.deepEqual(buttons.map(button => button.getAttribute('aria-disabled')), [null, 'true', 'true']);
    assert.equal(buttons[0].getAttribute('aria-label'), 'Invite Bea');
    buttons.forEach(button => button.click());
    assert.deepEqual(sent('invite_user').map(message => [message.payload, message.room]), [[{ user_id: 'u2' }, 'mine']]);
  });

  it('is only drawn again when the list changes, keeping the focus', () => {
    enterRoom();
    share().click();
    invitable([user('u2', 'Bea')]);
    const button = rows()[0].querySelector('button');
    button.focus();
    invitable([user('u2', 'Bea')]);
    assert.equal(rows()[0].querySelector('button'), button);
    invitable([user('u2', 'Bea'), user('u3', 'Cid')]);
    assert.notEqual(document.activeElement, button);
    assert.equal(document.activeElement.dataset.userId, 'u2');
    invitable([user('u9', 'Zoe')], 'elsewhere');
    assert.equal(rows().length, 2);
  });

  it('says so when nobody is online, without the link for the Administrator', () => {
    enterRoom();
    share().click();
    invitable([]);
    assert.match(section().querySelector('.owp-perm .owp-perm-hint').textContent, /Send them the link/);
    enterRoom({ isHost: false, isAdministrator: true });
    assert.ok(share());
    share().click();
    invitable([]);
    assert.equal(byId('owp-invite-copy'), null);
    assert.equal(section().querySelector('.owp-perm .owp-perm-hint').textContent, 'Nobody else has Jellyfin open.');
  });

  it('closes when this member stops being the host or Administrator', () => {
    enterRoom({ isHost: false, clientId: 'me' });
    assert.equal(share(), null);
    h.handleRoomAdministrator({ room: 'mine', payload: { user_id: 'u1', participant_ids: ['me'] } });
    assert.equal(share(), null);
    OWP.state.serverFeatures = ['direct_invites', 'room_administrator'];
    h.handleRoomAdministrator({ room: 'mine', payload: { user_id: 'u1', participant_ids: ['me'] } });
    share().click();
    h.handleRoomAdministrator({ room: 'mine', payload: { user_id: null, participant_ids: [] } });
    assert.equal(share(), null);
    assert.equal(section(), null);
    assert.equal(OWP.state.roomBarSection, '');
  });
});

describe('the invitation card', () => {
  it('names who invites and the title, without taking the focus', async () => {
    const focused = document.activeElement;
    invitation();
    await settle();
    assert.deepEqual(cardText(), ['Ana invites you to watch', 'Wing It!']);
    assert.equal(card().parentNode, document.body);
    assert.equal(document.activeElement, focused);
    OWP.ui.updateInviteCard();
    assert.deepEqual(announced, ['Ana invites you to watch: Wing It!']);
  });

  it('names an episode with its series', async () => {
    items[ITEM] = { Name: 'Pilot', Type: 'Episode', SeriesName: 'Show', ParentIndexNumber: 1, IndexNumber: 2 };
    invitation();
    await settle();
    assert.equal(cardText()[1], 'Show · S1:E2 · Pilot');
  });

  it('names the room when the title cannot be seen or there is none', async () => {
    items = {};
    invitation({ room_name: '<b>x</b>' });
    await settle();
    assert.deepEqual(cardText(), ['Ana invites you to their room', '<b>x</b>']);
    closed('i1');
    invitation({ id: 'i2', media_id: null });
    assert.deepEqual(cardText(), ['Ana invites you to their room', "Ana's room"]);
  });

  it('shows one at a time: the same room replaces, another waits', () => {
    invitation({ media_id: null });
    invitation({ id: 'i2', from: 'Bea', media_id: null });
    invitation({ id: 'i3', from: 'Cid', media_id: null }, 'third');
    assert.equal(document.querySelectorAll('#owp-invite-card').length, 1);
    assert.match(cardText()[0], /^Bea /);
    closed('i2');
    assert.match(cardText()[0], /^Cid /);
    closed('i3', false, 'third');
    assert.equal(card(), null);
  });

  it('goes when it expires, but not the one that replaced it sooner', t => {
    invitation({ media_id: null, expires_in_ms: 1000 });
    invitation({ id: 'i2', media_id: null, expires_in_ms: 5000 });
    t.mock.timers.tick(1000);
    assert.ok(card());
    t.mock.timers.tick(4000);
    assert.equal(card(), null);
  });

  it('declines at once, silently even if it had expired', () => {
    invitation({ media_id: null });
    byId('owp-invite-decline').click();
    assert.deepEqual(sent('answer_invite').map(message => [message.payload, message.room]), [[{ id: 'i1', accept: false }, 'other']]);
    assert.equal(card(), null);
    error('INVITE_EXPIRED');
    assert.deepEqual(toasts, []);
  });

  it('joins without approval once the server closes the accepted one', () => {
    reset({ rooms: [{ id: 'other', name: 'R', approval: true }] });
    invitation({ media_id: null });
    byId('owp-invite-accept').click();
    byId('owp-invite-accept').click();
    assert.equal(sent('answer_invite').length, 1);
    assert.equal(byId('owp-invite-accept').getAttribute('aria-disabled'), 'true');
    assert.equal(sent('join_room').length, 0);
    closed('i1', true);
    assert.equal(card(), null);
    assert.equal(sent('join_room')[0].room, 'other');
    assert.equal(OWP.state.pendingJoin, null);
    assert.deepEqual(toasts, []);
  });

  it('leaves the other room behind when it joins from one', () => {
    enterRoom({ rooms: [{ id: 'other', name: 'R', approval: true }] });
    OWP.state.queueItems = [{ id: 'q', title: 'Q' }];
    invitation({ media_id: null });
    byId('owp-invite-accept').click();
    closed('i1', true);
    assert.equal(sent('join_room')[0].room, 'other');
    assert.equal(OWP.state.roomId, 'mine');
    assert.deepEqual(toasts, []);
    h.handleRoomState({ type: 'room_state', room: 'other', payload: { name: 'R', host_id: 'x', participant_count: 2 } }, null);
    assert.equal(OWP.state.roomId, 'other');
    assert.equal(OWP.state.isHost, false);
    assert.deepEqual(OWP.state.queueItems, []);
    assert.equal(OWP.state.invitedRoomId, '');
  });

  it('closes and says so when it was no longer available', () => {
    invitation({ media_id: null });
    byId('owp-invite-accept').click();
    error('INVITE_EXPIRED');
    assert.equal(card(), null);
    assert.deepEqual(toasts, ['That invitation is no longer available.']);
  });

  it('goes on entering its room by any way', () => {
    invitation({ media_id: null });
    invites.onRoomEntered('other');
    assert.equal(card(), null);
  });

  it('keeps its presses from the player and goes below what is already there', () => {
    invitation({ media_id: null });
    let reached = false;
    document.body.addEventListener('click', () => { reached = true; });
    card().dispatchEvent({ type: 'click' });
    assert.equal(reached, false);
    globalThis.innerHeight = 720;
    const rect = (top, height) => ({ top, bottom: top + height, height, left: 900, right: 1260 });
    card().getBoundingClientRect = () => rect(72, 100);
    byId(PANEL_ID).getBoundingClientRect = () => rect(72, 50);
    OWP.ui.updateInviteCard();
    assert.equal(card().style.top, '130px');
    byId(PANEL_ID).classList.add('hide');
    OWP.ui.updateInviteCard();
    assert.equal(card().style.top, '');
    delete globalThis.innerHeight;
  });

  it('refusals of an invitation leave a pending join alone', () => {
    reset({ pendingJoin: { roomId: 'x' } });
    error('INVITE_TOO_SOON');
    error('USER_NOT_INVITABLE');
    assert.deepEqual(toasts, ['Wait a minute before inviting again.', "That person can't be invited right now."]);
    assert.deepEqual(OWP.state.pendingJoin, { roomId: 'x' });
  });
});

describe('Do not disturb', () => {
  const authenticate = features => h.handleAuthSuccess({ payload: { user_name: 'Me', features } });
  const toggle = () => byId('owp-dnd')?.querySelector('.owp-perm-switch');

  it('is told to the server on every authentication, only with the feature', () => {
    authenticate([]);
    assert.equal(sent('set_do_not_disturb').length, 0);
    authenticate(['direct_invites']);
    authenticate(['direct_invites']);
    assert.deepEqual(sent('set_do_not_disturb').map(message => message.payload), [{ on: false }, { on: false }]);
  });

  it('has a switch above the lobby footer, kept per user, that closes the cards', () => {
    OWP.ui.render(true);
    const footer = byId(PANEL_ID).querySelector('.owp-footer');
    assert.equal(footer.previousSibling.id, 'owp-dnd');
    invitation({ media_id: null });
    toggle().click();
    assert.equal(toggle().getAttribute('aria-checked'), 'true');
    assert.equal(card(), null);
    assert.equal(storage.get('owp-dnd-u1'), 'on');
    assert.deepEqual(sent('set_do_not_disturb').at(-1).payload, { on: true });
    invitation({ media_id: null });
    assert.equal(card(), null);
    OWP.state.userId = 'u2';
    assert.equal(invites.doNotDisturb(), false);
  });

  it('follows the other tabs of this browser', () => {
    OWP.ui.render(true);
    storage.set('owp-dnd-u1', 'on');
    onStorage({ key: 'owp-dnd-other' });
    assert.equal(sent('set_do_not_disturb').length, 0);
    onStorage({ key: 'owp-dnd-u1' });
    assert.deepEqual(sent('set_do_not_disturb').at(-1).payload, { on: true });
    assert.equal(toggle().getAttribute('aria-checked'), 'true');
  });

  it('works without storage and is not shown without the feature', () => {
    storageBroken = true;
    invites.setDoNotDisturb(true);
    assert.equal(invites.doNotDisturb(), true);
    invites.setDoNotDisturb(false);
    reset({ serverFeatures: [] });
    OWP.ui.render(true);
    assert.equal(byId('owp-dnd'), null);
  });
});
