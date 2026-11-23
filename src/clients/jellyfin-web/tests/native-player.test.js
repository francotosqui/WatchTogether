const { describe, it, beforeEach, afterEach } = require('node:test');
const assert = require('node:assert/strict');
const { FakeDocument } = require('./fake-dom.js');

const OWP = require('./setup.js');
require('../utils/video.js');
require('../utils/native-player.js');

const { fakeApi, addContainer, SIGNALS } = require('./native-api-fake.js');

let realDocument;

beforeEach(() => {
  realDocument = globalThis.document;
  globalThis.document = new FakeDocument();
  delete globalThis.api;
  OWP.nativePlayer.reset();
});

afterEach(() => {
  OWP.nativePlayer.reset();
  OWP.timers.clearScope('native');
  delete globalThis.api;
  globalThis.document = realDocument;
});

describe('finding the video of an mpv desktop client', () => {
  it('returns null without window.api', () => {
    addContainer(document);
    assert.equal(OWP.nativePlayer.getVideo(), null);
  });

  it('returns null without a .videoPlayerContainer', () => {
    globalThis.api = fakeApi();
    assert.equal(OWP.nativePlayer.getVideo(), null);
  });

  it('returns a NativeVideo for an empty .videoPlayerContainer', () => {
    globalThis.api = fakeApi();
    addContainer(document);
    assert.ok(OWP.nativePlayer.getVideo() instanceof OWP.nativePlayer.NativeVideo);
  });

  it('returns the same object for the same container', () => {
    globalThis.api = fakeApi();
    addContainer(document);
    assert.equal(OWP.nativePlayer.getVideo(), OWP.nativePlayer.getVideo());
  });

  it('returns a new object for a new container', () => {
    globalThis.api = fakeApi();
    const first = addContainer(document);
    const video = OWP.nativePlayer.getVideo();
    first.remove();
    addContainer(document);
    const next = OWP.nativePlayer.getVideo();
    assert.ok(next);
    assert.notEqual(next, video);
  });

  it('utils.getVideo prefers a real <video>', () => {
    globalThis.api = fakeApi();
    const container = addContainer(document);
    const element = document.createElement('video');
    container.appendChild(element);
    assert.equal(OWP.utils.getVideo(), element);
    assert.equal(OWP.nativePlayer.getVideo(), null);
  });

  it('utils.getVideo falls back to the mpv video', () => {
    globalThis.api = fakeApi();
    addContainer(document);
    assert.ok(OWP.utils.getVideo() instanceof OWP.nativePlayer.NativeVideo);
  });

  it('finds window.api that appears later', () => {
    addContainer(document);
    assert.equal(OWP.nativePlayer.getVideo(), null);
    globalThis.api = fakeApi();
    assert.ok(OWP.nativePlayer.getVideo());
    OWP.nativePlayer.getVideo();
    for (const name of SIGNALS) {
      assert.equal(globalThis.api.player[name].callbacks.length, 1, name);
    }
  });

  it('connects to a client without the buffering signal', () => {
    globalThis.api = fakeApi({ signals: SIGNALS.filter(name => name !== 'buffering') });
    addContainer(document);
    assert.ok(OWP.nativePlayer.getVideo());
    assert.equal(globalThis.api.player.positionUpdate.callbacks.length, 1);
  });
});


describe('reading and driving the mpv player as a video', () => {
  let now;
  let realNowMs;
  let video;
  let api;
  const flush = () => new Promise(resolve => setTimeout(resolve, 5));
  const record = (target) => {
    const seen = [];
    ['play', 'pause', 'ratechange', 'seeking', 'seeked'].forEach(type => target.addEventListener(type, () => seen.push(type)));
    return seen;
  };
  const calls = name => api.player.calls.filter(call => call[0] === name).map(call => call.slice(1));

  beforeEach(() => {
    realNowMs = OWP.utils.nowMs;
    now = 1000;
    OWP.utils.nowMs = () => now;
    api = globalThis.api = fakeApi();
    addContainer(document);
    video = OWP.nativePlayer.getVideo();
    video._setLoaded();
    video._onPosition(10000);
  });

  afterEach(() => {
    OWP.utils.nowMs = realNowMs;
  });

  it('extrapolates while playing', async () => {
    video.play();
    now += 200;
    assert.ok(Math.abs(video.currentTime - 10.2) < 0.001, String(video.currentTime));
  });

  it('stops extrapolating after NATIVE_STALL_MS', () => {
    video.play();
    now += 5000;
    assert.ok(Math.abs(video.currentTime - 10.8) < 0.001, String(video.currentTime));
  });

  it('does not extrapolate while paused', () => {
    now += 300;
    assert.equal(video.paused, true);
    assert.equal(video.currentTime, 10);
  });

  it('keeps the position a pause stops at', () => {
    video.play();
    now += 300;
    video.pause();
    now += 300;
    assert.ok(Math.abs(video.currentTime - 10.3) < 0.001, String(video.currentTime));
  });

  it('reads the seek target while seeking', () => {
    video.play();
    video.currentTime = 42;
    now += 300;
    assert.equal(video.seeking, true);
    assert.equal(video.currentTime, 42);
  });

  it('extrapolates with the rounded rate', () => {
    video.play();
    video.playbackRate = 1.0374;
    assert.equal(video.playbackRate, 1.037);
    now += 500;
    assert.ok(Math.abs(video.currentTime - 10.5185) < 0.001, String(video.currentTime));
  });

  it('currentTime setter seeks in whole ms', () => {
    video.currentTime = 12.3456;
    assert.deepEqual(calls('seekTo'), [[12346]]);
  });

  it('ignores a rate within NATIVE_RATE_EPSILON', async () => {
    const seen = record(video);
    video.playbackRate = 1.0003;
    video.playbackRate = 1.0003;
    assert.deepEqual(calls('setPlaybackRate'), []);
    video.playbackRate = 1.05;
    await flush();
    assert.deepEqual(calls('setPlaybackRate'), [[1050]]);
    assert.deepEqual(seen, ['ratechange']);
  });

  it('play() resolves and fires play once', async () => {
    const seen = record(video);
    const result = video.play();
    assert.equal(video.paused, false);
    assert.ok(result instanceof Promise);
    await result;
    await flush();
    assert.deepEqual(seen, ['play']);
    video.play();
    await flush();
    assert.deepEqual(seen, ['play']);
    assert.equal(calls('play').length, 2);
  });

  it('pause() fires pause once', async () => {
    video.play();
    await flush();
    const seen = record(video);
    video.pause();
    assert.equal(video.paused, true);
    video.pause();
    await flush();
    assert.deepEqual(seen, ['pause']);
    assert.equal(calls('pause').length, 2);
  });

  it('fires events after the call returns, in order', async () => {
    const seen = record(video);
    video.play();
    video.pause();
    assert.deepEqual(seen, []);
    await flush();
    assert.deepEqual(seen, ['play', 'pause']);
  });

  it('buffered reads window._bufferedRanges in ticks', () => {
    globalThis._bufferedRanges = [{ start: 0, end: 300000000 }];
    try {
      assert.equal(video.buffered.length, 1);
      assert.equal(video.buffered.start(0), 0);
      assert.equal(video.buffered.end(0), 30);
    } finally {
      delete globalThis._bufferedRanges;
    }
    assert.equal(video.buffered.length, 0);
  });

  it('closest and isConnected follow the container', () => {
    const container = document.querySelector('.videoPlayerContainer');
    assert.equal(video.closest('.videoPlayerContainer'), container);
    assert.equal(video.closest('.page'), null);
    assert.equal(video.isConnected, true);
    container.remove();
    assert.equal(video.isConnected, false);
  });

  it('reads like a loaded video', () => {
    assert.equal(video.readyState, 4);
    assert.equal(video.networkState, 1);
    assert.equal(video.ended, false);
    assert.equal(video.error, null);
    assert.ok(Number.isNaN(video.duration));
  });
});

describe('events of the mpv video after OWP clears its timers', () => {
  it('still fire', async () => {
    globalThis.api = fakeApi();
    addContainer(document);
    const video = OWP.nativePlayer.getVideo();
    video._setLoaded();
    const seen = [];
    video.addEventListener('play', () => seen.push('play'));
    video.addEventListener('pause', () => seen.push('pause'));
    video.play();
    OWP.timers.clearAll();
    await new Promise(resolve => setTimeout(resolve, 5));
    video.pause();
    await new Promise(resolve => setTimeout(resolve, 5));
    assert.deepEqual(seen, ['play', 'pause']);
  });
});
