// OWP's own playback modules over the mpv video: a host on Jellium sends
// the room what a host in a browser would send for the same actions, and a
// guest on Jellium follows the room.
const { describe, it, beforeEach, afterEach } = require('node:test');
const assert = require('node:assert/strict');
const { FakeDocument } = require('./fake-dom.js');
const { fakeApi, addContainer } = require('./native-api-fake.js');

const OWP = require('./setup.js');
let sent;
let now;
OWP.ui = { showToast: () => {}, updateSyncIndicator: () => {} };
OWP.actions = { send: (type, payload) => sent.push([type, payload]) };
require('../utils/video.js');
require('../utils/native-player.js');
require('../utils/media.js');
OWP.utils.log = () => {};
OWP.utils.getPlaybackManager = () => null;
require('../playback/play.js');
require('../playback/bind.js');
require('../playback/sync.js');

const realNowMs = OWP.utils.nowMs;
const realGetServerNow = OWP.utils.getServerNow;
const realTimers = { setInterval: OWP.timers.setInterval, clear: OWP.timers.clear };
const flush = () => new Promise(resolve => setTimeout(resolve, 5));
const round = value => Math.round(value * 100) / 100;
const messages = () => sent.map(([type, payload]) =>
  `${type} ${payload.action || payload.play_state || ''} ${round(payload.position ?? payload.start_pos ?? 0)}`);

const hostState = () => ({
  inRoom: true,
  isHost: true,
  isAdministrator: false,
  isSyncing: false,
  isBuffering: false,
  guestPaused: false,
  suppressUntil: 0,
  bound: false,
  currentVideoElement: null,
  videoListeners: null,
  streamReloadUntil: 0,
  streamReloadResume: false,
  pendingMediaId: '',
  pendingMediaUntil: 0,
  pendingPlayUntil: 0,
  hostPendingPlayState: '',
  hostAppliedPlayState: 'playing',
  lastPlayedPosition: 0,
  lastPlayedPlaying: false,
  lastSentPosition: 0,
  lastSeekSentAt: 0,
  lastStateSentAt: 0,
  wantsToPlay: true
});

let realDocument;
let api;

beforeEach(() => {
  realDocument = globalThis.document;
  globalThis.document = new FakeDocument();
  delete globalThis.api;
  delete globalThis.NowPlayingItem;
  OWP.nativePlayer.reset();
  sent = [];
  now = 100000;
  OWP.utils.nowMs = () => now;
  OWP.utils.getServerNow = () => now;
  // Neither the state broadcast nor the stall check runs by itself here.
  OWP.timers.setInterval = () => 1;
  OWP.timers.clear = () => {};
});

afterEach(() => {
  OWP.playback.cleanupVideoListeners();
  OWP.nativePlayer.reset();
  OWP.utils.nowMs = realNowMs;
  OWP.utils.getServerNow = realGetServerNow;
  Object.assign(OWP.timers, realTimers);
  delete globalThis.api;
  delete globalThis.NowPlayingItem;
  globalThis.document = realDocument;
});

// A <video> in the page, playing, that fires the given steps as a browser
// would: each step sets the element's state, then fires its event.
const runBrowser = async (steps) => {
  const container = addContainer(document);
  const video = document.createElement('video');
  Object.assign(video, { currentTime: 100, paused: false, readyState: 4, seeking: false, ended: false, playbackRate: 1 });
  video.removeEventListener = (type, listener) => {
    video.listeners[type] = (video.listeners[type] || []).filter(entry => entry !== listener);
  };
  container.appendChild(video);
  Object.assign(OWP.state, hostState());
  OWP.playback.bindVideo();
  for (const [type, props = {}, advance = 0] of steps) {
    now += advance;
    Object.assign(video, props);
    video.dispatchEvent({ type, bubbles: false });
  }
  const result = messages();
  OWP.playback.cleanupVideoListeners();
  container.remove();
  sent = [];
  return result;
};

// The same, on Jellium: mpv playing at 100 s; each step is a call on
// window.api.player (a signal or a method, as Jellyfin's player makes them).
const runJellium = async (steps) => {
  api = globalThis.api = fakeApi();
  OWP.nativePlayer.reset();
  const container = addContainer(document);
  OWP.nativePlayer.getVideo();
  api.player.load('https://media/item-1', { startMilliseconds: 100000, autoplay: true }, { type: 'video' }, 1, 1, 0, null, null, () => {});
  api.player.playing();
  api.player.positionUpdate(100000);
  await flush();
  Object.assign(OWP.state, hostState());
  OWP.playback.bindVideo();
  for (const [name, args = [], advance = 0] of steps) {
    now += advance;
    api.player[name](...args);
    await flush();
  }
  const result = messages();
  OWP.playback.cleanupVideoListeners();
  container.remove();
  sent = [];
  return result;
};

describe('a host on Jellium sends what a host in a browser sends', () => {
  it('host: a pause from the OSD is sent once', async () => {
    // A browser fires timeupdate while playing; mpv reports positions.
    const browser = await runBrowser([
      ['timeupdate', { currentTime: 103 }, 3000],
      ['pause', { paused: true }, 0]
    ]);
    const jellium = await runJellium([
      ['positionUpdate', [103000], 3000],
      ['paused', [], 0]
    ]);
    assert.deepEqual(browser, ['player_event pause 103', 'state_update paused 103']);
    assert.deepEqual(jellium, browser);
  });

  // Jellyfin Desktop tells a pause half a second late while it buffers: the
  // room gets it where the host asked for it, as from a browser.
  it('host: a pause from the OSD is sent where it was asked', async () => {
    const browser = await runBrowser([
      ['timeupdate', { currentTime: 103 }, 3000],
      ['pause', { paused: true, currentTime: 103.03 }, 30]
    ]);
    const jellium = await runJellium([
      ['positionUpdate', [103000], 3000],
      ['pause', [], 30],
      ['paused', [], 480]
    ]);
    assert.deepEqual(browser, ['player_event pause 103.03', 'state_update paused 103.03']);
    assert.deepEqual(jellium, browser);
  });

  // A paused <video> goes on loading and the room learns the pause once it
  // can play; a paused mpv tells no such moment, so the pause ends the wait.
  it('host: a pause during a buffering is sent to the room', async () => {
    const jellium = await runJellium([
      ['positionUpdate', [103000], 3000],
      ['buffering', [20], 0],
      ['pause', [], 200]
    ]);
    assert.deepEqual(jellium, ['player_event buffering 103', 'player_event pause 103', 'state_update paused 103']);
  });

  it('host: a seek from the OSD is sent once', async () => {
    const browser = await runBrowser([
      ['seeking', { seeking: true, currentTime: 300 }, 3000],
      ['seeked', { seeking: false, currentTime: 300 }, 0]
    ]);
    const jellium = await runJellium([
      ['seekTo', [300000], 3000],
      ['seeking', [], 0],
      ['positionUpdate', [300000], 0]
    ]);
    assert.deepEqual(browser, ['player_event seek 300', 'state_update playing 300']);
    assert.deepEqual(jellium, browser);
  });

  it('host: loading the next item sends what a browser sends', async () => {
    const browser = await runBrowser([
      ['timeupdate', { currentTime: 237.9 }, 3000],
      ['pause', { paused: true, ended: true }, 0],
      ['ended', {}, 0],
      ['emptied', { readyState: 0, currentTime: 0, ended: false }, 300],
      ['play', { paused: false }, 0],
      ['loadeddata', { readyState: 4 }, 500],
      ['canplay', {}, 0],
      ['playing', {}, 0]
    ]);
    const jellium = await runJellium([
      ['positionUpdate', [237900], 3000],
      ['finished', [], 0],
      ['load', ['https://media/item-2', { startMilliseconds: 0, autoplay: true }, { type: 'video' }, 1, 1, 0, null, null, () => {}], 300],
      ['paused', [], 0],
      ['playing', [], 500],
      ['positionUpdate', [0], 0]
    ]);
    assert.deepEqual(jellium, browser);
  });

  it('host: an external audio reload is a stream reload', async () => {
    const jellium = await runJellium([
      ['positionUpdate', [737900], 3000],
      ['load', ['https://media/item-1?audio=3', { startMilliseconds: 737900, autoplay: true }, { type: 'video' }, 1, 1, 0, null, null, () => {}], 0],
      ['playing', [], 2000],
      ['positionUpdate', [737950], 0]
    ]);
    const actions = jellium.filter(line => line.startsWith('player_event'));
    assert.deepEqual(actions.map(line => line.split(' ')[1]), ['buffering', 'play']);
    assert.ok(!jellium.some(line => line.startsWith('player_event pause')));
    assert.equal(OWP.state.streamReloadUntil, 0);
  });
});

describe('a guest on Jellium follows the room', () => {
  const guestState = (playState) => ({
    ...hostState(),
    isHost: false,
    hostAppliedPlayState: '',
    sharedPlaybackControl: false,
    roomPermissions: { seek: false },
    lastSyncServerTs: now,
    lastSyncPosition: 100,
    lastSyncPlayState: playState,
    isInitialSync: false,
    initialSyncUntil: 0,
    syncCooldownUntil: 0,
    syncStatus: 'synced',
    roomWaiting: false
  });

  const playOnJellium = async (positionMs) => {
    api = globalThis.api = fakeApi();
    addContainer(document);
    OWP.nativePlayer.getVideo();
    api.player.load('https://media/item-1', { startMilliseconds: positionMs, autoplay: true }, { type: 'video' }, 1, 1, 0, null, null, () => {});
    api.player.playing();
    api.player.positionUpdate(positionMs);
    await flush();
  };

  it('guest: drift becomes a rounded rate', async () => {
    await playOnJellium(99500);
    Object.assign(OWP.state, guestState('playing'));
    OWP.playback.bindVideo();
    OWP.playback.syncLoop();
    const rates = api.player.calls.filter(call => call[0] === 'setPlaybackRate').map(call => call[1]);
    assert.equal(rates.length, 1);
    assert.ok(Number.isInteger(rates[0]) && rates[0] > 1000 && rates[0] <= 1150, String(rates[0]));
  });

  it('guest: a room pause pauses mpv and sends nothing', async () => {
    await playOnJellium(100000);
    Object.assign(OWP.state, guestState('paused'));
    OWP.playback.bindVideo();
    OWP.playback.syncLoop();
    await flush();
    assert.equal(api.player.calls.filter(call => call[0] === 'pause').length, 1);
    assert.equal(OWP.utils.getVideo().paused, true);
    assert.deepEqual(sent, []);
  });

  it('guest: create room is enabled while mpv plays', async () => {
    globalThis.NowPlayingItem = { Id: 'a'.repeat(32) };
    assert.equal(OWP.utils.getPlayingItemId(), null);
    await playOnJellium(100000);
    assert.equal(OWP.utils.getPlayingItemId(), 'a'.repeat(32));
  });
});
