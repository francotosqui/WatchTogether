const { describe, it, beforeEach } = require('node:test');
const assert = require('node:assert/strict');
const { FakeDocument } = require('./fake-dom.js');
const OWP = require('./setup.js');

globalThis.document = new FakeDocument();
OWP.ui = {};
require('../ws/send.js');
require('../app/saved-sessions.js');
require('../ws/handlers/room.js');
require('../ws/validation.js');

const envelope = (type, payload, extra = {}) => ({ type, payload, ts: 1, server_ts: 2, ...extra });
const validate = message => OWP.wsValidation.validateMessage(message).valid;

describe('configurable room limits', () => {
  let toasts;
  let sent;
  beforeEach(() => {
    toasts = [];
    sent = [];
    globalThis.document = new FakeDocument();
    Object.assign(OWP.state, OWP.stateFactories.createState(), {
      ws: { readyState: 1, send: raw => sent.push(JSON.parse(raw)) }
    });
    OWP.ui.showToast = message => toasts.push(message);
    OWP.ui.updateRoomListUI = () => {};
    OWP.ui.render = () => {};
  });

  it('reads rooms as large as the highest limits a server can set', () => {
    const participant = { name: 'Ana', is_host: false };
    const list = count => envelope('participant_list', { participants: Array(count).fill(participant) }, { room: 'r' });
    assert.equal(validate(list(100)), true);
    assert.equal(validate(list(101)), false);
    assert.equal(validate(envelope('participants_update', { participant_count: 100 }, { room: 'r' })), true);
    assert.equal(validate(envelope('participants_update', { participant_count: 101 }, { room: 'r' })), false);
    const item = { id: 'a'.repeat(32), title: 'Pilot' };
    const queue = count => envelope('queue_state', {
      items: Array(count).fill(item), current: null, last_added: null, countdown_until: null
    }, { room: 'r' });
    assert.equal(validate(queue(100)), true);
    assert.equal(validate(queue(101)), false);
    const unavailable = count => envelope('queue_details', {
      suggestions: [], unavailable: Array(count).fill({ id: item.id, names: ['Ana'], you: false })
    }, { room: 'r' });
    assert.equal(validate(unavailable(110)), true);
    assert.equal(validate(unavailable(111)), false);
    const saved = count => envelope('saved_sessions', {
      request_id: '1',
      sessions: [{ id: '11111111-1111-4111-8111-111111111111', name: 'Night', media_id: item.id, media_title: 'Pilot',
        position: 0, queue_count: count, saved_at_ms: 1, expires_at_ms: null, active: false }]
    });
    assert.equal(validate(saved(100)), true);
    assert.equal(validate(saved(101)), false);
  });

  it('says in each language why there is no room, or why it closed', () => {
    const expected = {
      en: ['The server has no room for another watch party', 'You already have as many rooms open as this server allows', 'The room closed because nobody was using it'],
      es: ['El servidor ya tiene el máximo de salas abiertas', 'Ya tenés abiertas todas las salas que permite este servidor', 'La sala se cerró porque nadie la estaba usando'],
      fr: ['Le serveur a déjà atteint son nombre maximal de salons', 'Vous avez déjà ouvert tous les salons autorisés par ce serveur', "Le salon a été fermé car personne ne l'utilisait"],
      de: ['Der Server hat bereits die maximale Anzahl an Räumen', 'Du hast bereits so viele Räume geöffnet, wie dieser Server erlaubt', 'Der Raum wurde geschlossen, weil ihn niemand genutzt hat']
    };
    const { localizeServerError, localizeRoomClosedReason } = OWP.i18n;
    for (const [language, texts] of Object.entries(expected)) {
      document.documentElement.lang = language;
      assert.deepEqual([
        localizeServerError('ROOM_LIMIT_REACHED', 'The server has reached its limit of open rooms'),
        localizeServerError('USER_ROOM_LIMIT_REACHED', 'You have reached your limit of open rooms'),
        localizeRoomClosedReason('The room was closed because nobody used it')
      ], texts, language);
    }
  });

  it('leaves whoever is refused a room where they were', () => {
    for (const code of ['ROOM_LIMIT_REACHED', 'USER_ROOM_LIMIT_REACHED']) {
      const pendingJoin = { roomId: 'asked' };
      Object.assign(OWP.state, { createRoomPending: true, pendingJoin, roomId: 'asked', inRoom: false });
      OWP._wsHandlers.handleError({ payload: { code, message: 'refused' } });
      // The request to join another room still waits: the server kept it.
      assert.equal(OWP.state.pendingJoin, pendingJoin);
      assert.equal(OWP.state.roomId, 'asked');
      assert.equal(OWP.state.createRoomPending, false);
    }
    assert.equal(toasts.length, 2);
  });

  it('says why a saved session cannot be resumed', () => {
    for (const [code, key] of [['ROOM_LIMIT_REACHED', 'errorRoomLimit'], ['USER_ROOM_LIMIT_REACHED', 'errorUserRoomLimit']]) {
      Object.assign(OWP.state, { userId: 'account', serverFeatures: ['persistent_rooms'], connectionPhase: 'authenticated' });
      window.ApiClient = { getCurrentUserId: () => 'account' };
      OWP.state.savedListRequest = { requestId: '1', userId: 'account', ws: OWP.state.ws };
      OWP.ui.renderSavedSessions = () => {};
      OWP.savedSessions.onError({ payload: { request_id: '1', code } });
      assert.equal(OWP.state.savedSessionsError, OWP.i18n.t(key), code);
    }
  });
});
