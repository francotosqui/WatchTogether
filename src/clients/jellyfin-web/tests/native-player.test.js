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

describe('mpv player signals as video events', () => {
  let now;
  let realNowMs;
  let api;
  let video;
  let seen;
  const EVENTS = ['emptied', 'loadeddata', 'canplay', 'play', 'playing', 'pause', 'seeking',
    'seeked', 'waiting', 'timeupdate', 'ended', 'ratechange', 'error'];
  const flush = () => new Promise(resolve => setTimeout(resolve, 5));
  const take = async () => {
    await flush();
    return seen.splice(0);
  };
  const calls = name => api.player.calls.filter(call => call[0] === name).map(call => call.slice(1));
  const load = (url = 'https://media/stream?n=1', autoplay = true) =>
    api.player.load(url, { startMilliseconds: 0, autoplay }, { type: 'video' }, 1, 1, 0, null, null, () => {});
  const startPlaying = async () => {
    load();
    api.player.playing();
    api.player.positionUpdate(1000);
    await take();
  };

  beforeEach(() => {
    realNowMs = OWP.utils.nowMs;
    now = 1000;
    OWP.utils.nowMs = () => now;
    api = globalThis.api = fakeApi();
    addContainer(document);
    video = OWP.nativePlayer.getVideo();
    seen = [];
    EVENTS.forEach(type => video.addEventListener(type, () => seen.push(type)));
  });

  afterEach(() => {
    OWP.utils.nowMs = realNowMs;
  });

  it('load with autoplay', async () => {
    await startPlaying();
    load('https://media/stream?n=2');
    assert.deepEqual(await take(), ['emptied', 'play']);
    assert.equal(video.currentSrc, 'https://media/stream?n=2');
    assert.equal(video.readyState, 0);
    assert.equal(video.paused, false);
    assert.equal(calls('load').length, 2);
    assert.equal(calls('load')[1][0], 'https://media/stream?n=2');
  });

  it('first load into an empty player fires no emptied', async () => {
    load();
    assert.deepEqual(await take(), ['play']);
  });

  it('paused while loading fires nothing', async () => {
    load();
    await take();
    api.player.paused();
    assert.deepEqual(await take(), []);
    assert.equal(video.paused, false);
  });

  it('first playing after load', async () => {
    load();
    await take();
    api.player.playing();
    assert.deepEqual(await take(), ['loadeddata', 'canplay', 'playing']);
    assert.equal(video.readyState, 4);
  });

  it('first playing after a load without autoplay', async () => {
    load('https://media/stream?n=1', false);
    assert.deepEqual(await take(), []);
    api.player.playing();
    assert.deepEqual(await take(), ['loadeddata', 'canplay', 'play', 'playing']);
  });

  it('a first position also ends loading', async () => {
    load();
    await take();
    api.player.positionUpdate(40);
    assert.deepEqual(await take(), ['loadeddata', 'canplay', 'playing', 'timeupdate']);
  });

  it('a position after a stop does not load the video again', async () => {
    await startPlaying();
    api.player.canceled();
    await take();
    api.player.positionUpdate(5000);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), []);
    assert.equal(video.readyState, 0);
  });

  it('a first position after a paused load keeps it paused', async () => {
    load('https://media/stream?n=1', false);
    await take();
    api.player.positionUpdate(0);
    assert.deepEqual(await take(), ['loadeddata', 'canplay', 'timeupdate']);
    assert.equal(video.paused, true);
  });

  it('paused then playing', async () => {
    await startPlaying();
    api.player.paused();
    assert.deepEqual(await take(), ['pause']);
    assert.equal(video.paused, true);
    api.player.playing();
    assert.deepEqual(await take(), ['play', 'playing']);
  });

  it('play() is confirmed by playing', async () => {
    await startPlaying();
    video.pause();
    await take();
    video.play();
    assert.deepEqual(await take(), ['play']);
    api.player.playing();
    assert.deepEqual(await take(), ['playing']);
  });

  it('seek through seekTo and the seeking signal fires seeking once', async () => {
    await startPlaying();
    api.player.seekTo(60000);
    api.player.seeking();
    assert.deepEqual(await take(), ['seeking']);
    assert.equal(video.seeking, true);
    assert.equal(video.currentTime, 60);
    api.player.positionUpdate(60000);
    const events = await take();
    assert.equal(events[0], 'seeked');
    assert.equal(video.seeking, false);
  });

  it('a seek from OWP goes through the wrapper once', async () => {
    await startPlaying();
    video.currentTime = 30;
    assert.deepEqual(calls('seekTo'), [[30000]]);
    assert.deepEqual(await take(), ['seeking']);
  });

  it('seek without wrapper is detected by a jump', async () => {
    const frozen = fakeApi();
    Object.freeze(frozen.player);
    globalThis.api = frozen;
    api = frozen;
    OWP.nativePlayer.reset();
    video = OWP.nativePlayer.getVideo();
    EVENTS.forEach(type => video.addEventListener(type, () => seen.push(type)));
    frozen.player.playing();
    frozen.player.positionUpdate(1000);
    await take();
    now += 50;
    frozen.player.positionUpdate(1050);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), []);
    now += 50;
    frozen.player.positionUpdate(90000);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['seeking', 'seeked']);
  });

  it('a slow seek shows as buffering, as a <video> waiting for data', async () => {
    await startPlaying();
    api.player.seekTo(60000);
    api.player.seeking();
    await take();
    now += OWP.constants.NATIVE_STALL_MS + 1;
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), ['waiting']);
    assert.equal(video.readyState, 2);
    now += 2000;
    api.player.positionUpdate(60000);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['seeked', 'canplay', 'playing']);
    assert.equal(video.readyState, 4);
  });

  it('a module loaded again during playback takes the item that plays', async () => {
    await startPlaying();
    delete require.cache[require.resolve('../utils/native-player.js')];
    require('../utils/native-player.js');
    const again = OWP.nativePlayer.getVideo();
    const events = [];
    ['play', 'playing'].forEach(type => again.addEventListener(type, () => events.push(type)));
    now += 50;
    api.player.positionUpdate(1050);
    now += 50;
    api.player.positionUpdate(1100);
    await take();
    assert.equal(again.readyState, 4);
    assert.equal(again.paused, false);
    assert.deepEqual(events, ['play', 'playing']);
  });

  it('an item that started before OWP found window.api is taken when it plays', async () => {
    const late = fakeApi();
    globalThis.api = undefined;
    OWP.nativePlayer.reset();
    late.player.load('https://media/early', { startMilliseconds: 0, autoplay: true }, { type: 'video' }, 1, 1, 0, null, null, () => {});
    late.player.playing();
    globalThis.api = late;
    const found = OWP.nativePlayer.getVideo();
    now += 50;
    late.player.positionUpdate(3000);
    await take();
    assert.equal(found.readyState, 4);
    assert.equal(found.paused, false);
    late.player.canceled();
    late.player.positionUpdate(3100);
    assert.equal(found.readyState, 0, 'a stray position after a stop does not revive it');
  });

  it('seek timeout', async () => {
    await startPlaying();
    video.currentTime = 30;
    await take();
    now += OWP.constants.NATIVE_SEEK_TIMEOUT_MS + 1;
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), ['seeked']);
    assert.equal(video.seeking, false);
  });

  it('stall is inferred', async () => {
    await startPlaying();
    now += OWP.constants.NATIVE_STALL_MS - 100;
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), []);
    now += 200;
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), ['waiting']);
    assert.equal(video.readyState, 2);
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), []);
    now += 300;
    api.player.positionUpdate(1900);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['canplay', 'playing']);
    assert.equal(video.readyState, 4);
  });

  it('no stall while paused or loading', async () => {
    load();
    now += 5000;
    OWP.nativePlayer.checkStall();
    assert.deepEqual((await take()).filter(type => type !== 'play'), []);
    api.player.playing();
    api.player.positionUpdate(0);
    api.player.paused();
    await take();
    now += 5000;
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), []);
  });

  it('buffering signal', async () => {
    await startPlaying();
    api.player.buffering(10);
    api.player.buffering(50);
    assert.deepEqual(await take(), ['waiting']);
    api.player.playing();
    assert.deepEqual(await take(), ['canplay', 'playing']);
  });

  it('buffering at 100% is not a stall', async () => {
    await startPlaying();
    api.player.buffering(100);
    assert.deepEqual(await take(), []);
    assert.equal(video.readyState, 4);
  });

  it('repeated positions do not hide a stall', async () => {
    await startPlaying();
    now += 500;
    api.player.positionUpdate(1000);
    await take();
    assert.ok(Math.abs(video.currentTime - 1.5) < 0.001, String(video.currentTime));
    now += 400;
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), ['waiting']);
    assert.equal(video.currentTime, 1);
  });

  it('a stale position does not end a seek', async () => {
    await startPlaying();
    api.player.seekTo(60000);
    await take();
    api.player.positionUpdate(1050);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), []);
    assert.equal(video.seeking, true);
    assert.equal(video.currentTime, 60);
    api.player.positionUpdate(60000);
    assert.equal((await take())[0], 'seeked');
    assert.equal(video.seeking, false);
  });

  // Seen on Jellium: a seek of half a second back, with the position from
  // before it told 1 ms after the call and the target 7 ms later.
  it('a position from before a short seek does not end it', async () => {
    await startPlaying();
    const at = [];
    video.addEventListener('seeked', () => at.push(video.currentTime));
    now += 100;
    api.player.positionUpdate(1100);
    await take();
    api.player.seekTo(600);
    now += 1;
    api.player.positionUpdate(1100);
    await flush();
    now += 7;
    api.player.positionUpdate(600);
    await flush();
    now += 1;
    api.player.seeking();
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['seeking', 'seeked']);
    assert.deepEqual(at, [0.6]);
  });

  it('a short seek while paused ends at its target, not at the position before', async () => {
    await startPlaying();
    api.player.pause();
    api.player.paused();
    await take();
    const at = [];
    video.addEventListener('seeked', () => at.push(video.currentTime));
    video.currentTime = 2.5;
    api.player.positionUpdate(1000);
    await flush();
    api.player.positionUpdate(2500);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['seeking', 'seeked']);
    assert.deepEqual(at, [2.5]);
  });

  // Codex's review: OWP seeks to targets finer than a millisecond and the
  // wrapped call rounds them; that is still the same seek. Jellyfin Desktop
  // may tell the target 1 ms off.
  it('a seek to a target finer than a millisecond keeps where it started', async () => {
    await startPlaying();
    const at = [];
    video.addEventListener('seeked', () => at.push(video.currentTime));
    video.currentTime = 0.5004;
    assert.deepEqual(calls('seekTo'), [[500]]);
    api.player.positionUpdate(501);
    await take();
    assert.deepEqual(at, [0.501]);
    assert.equal(video.seeking, false);
  });

  // Too short to tell a position from before it apart from its target.
  it('a seek shorter than NATIVE_SEEK_STALE_MIN_SEC ends at any close position', async () => {
    await startPlaying();
    video.currentTime = 0.95;
    api.player.positionUpdate(976);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['seeking', 'seeked']);
    assert.equal(video.seeking, false);
  });

  it('a second seek before the first ends waits for its own target', async () => {
    await startPlaying();
    const at = [];
    video.addEventListener('seeked', () => at.push(video.currentTime));
    api.player.seekTo(50000);
    api.player.seekTo(52000);
    api.player.positionUpdate(50000);
    await flush();
    api.player.positionUpdate(52000);
    await take();
    assert.deepEqual(at, [52]);
  });

  // Codex's case: a seek told only by the seeking signal (a control outside
  // the page) has no known target; the next position is where it went.
  it('a seek told only by its signal ends at the next position, however far', async () => {
    await startPlaying();
    now += 50;
    api.player.seeking();
    now += 50;
    api.player.positionUpdate(90000);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['seeking', 'seeked']);
    assert.equal(video.currentTime, 90);
    assert.equal(video.seeking, false);
  });

  it('seek timeout keeps the target', async () => {
    await startPlaying();
    video.currentTime = 30;
    await take();
    now += OWP.constants.NATIVE_SEEK_TIMEOUT_MS + 1;
    OWP.nativePlayer.checkStall();
    await take();
    assert.ok(Math.abs(video.currentTime - 30) < 0.001, String(video.currentTime));
  });

  // mpv reports the shown frame's time: steps of one frame (24 fps here),
  // arriving every 100 ms as Jellyfin Desktop sends them, a few ms late or
  // early. What OWP reads must not jump with each report.
  const playFrameReports = async (reportEveryMs, seconds) => {
    await startPlaying();
    const startAt = now;
    const frame = 1 / 24;
    const errors = [];
    const lateness = [0, 7, 3, 9, 1, 5];
    let nextReport = startAt + reportEveryMs;
    let index = 0;
    for (let t = startAt; t <= startAt + seconds * 1000; t += 10) {
      now = t;
      if (t >= nextReport) {
        const shownAt = nextReport - lateness[index++ % lateness.length];
        const truePosition = 1 + (shownAt - startAt) / 1000;
        api.player.positionUpdate(Math.floor(truePosition / frame) * frame * 1000);
        nextReport += reportEveryMs;
      }
      if (t - startAt > 3000) errors.push(video.currentTime - (1 + (t - startAt) / 1000));
    }
    return Math.max(...errors) - Math.min(...errors);
  };

  it('frame-stepped reports every 100 ms do not make the position jitter', async () => {
    const spread = await playFrameReports(100, 10);
    assert.ok(spread < 0.015, `spread ${spread.toFixed(4)} s`);
  });

  // Jellium reported every ~47 ms on this 24 fps video (measured 22/11).
  it('frame-stepped reports every 47 ms do not make the position jitter', async () => {
    const spread = await playFrameReports(47, 10);
    assert.ok(spread < 0.015, `spread ${spread.toFixed(4)} s`);
  });

  it('a report far from the estimate is taken at once', async () => {
    await startPlaying();
    now += 100;
    api.player.positionUpdate(1100);
    now += 100;
    api.player.positionUpdate(1700);
    assert.ok(Math.abs(video.currentTime - 1.7) < 0.001, String(video.currentTime));
  });

  it('the first report after a seek is taken at once', async () => {
    await startPlaying();
    api.player.seekTo(60000);
    now += 50;
    api.player.positionUpdate(60020);
    assert.ok(Math.abs(video.currentTime - 60.02) < 0.001, String(video.currentTime));
  });

  it('timeupdate is throttled', async () => {
    await startPlaying();
    now += OWP.constants.NATIVE_TIMEUPDATE_MS;
    for (let i = 1; i <= 10; i++) {
      api.player.positionUpdate(1000 + i * 20);
      now += 20;
    }
    assert.deepEqual(await take(), ['timeupdate']);
  });

  it('finished', async () => {
    await startPlaying();
    api.player.finished();
    assert.deepEqual(await take(), ['pause', 'ended']);
    assert.equal(video.ended, true);
    assert.equal(video.paused, true);
    assert.equal(video.readyState, 4);
  });

  it('stopped and canceled: pause then emptied, as a browser stopping a video', async () => {
    await startPlaying();
    let readyStateAtPause = null;
    video.addEventListener('pause', () => { readyStateAtPause = video.readyState; });
    api.player.canceled();
    api.player.stopped();
    assert.deepEqual(await take(), ['pause', 'emptied']);
    assert.equal(readyStateAtPause, 0);
    assert.equal(video.readyState, 0);
  });

  it('the next item after an end fires one emptied', async () => {
    await startPlaying();
    api.player.finished();
    api.player.canceled();
    assert.deepEqual(await take(), ['pause', 'ended', 'emptied']);
    load('https://media/stream?n=2');
    assert.deepEqual(await take(), ['play']);
  });

  it('error', async () => {
    await startPlaying();
    api.player.error('decode failed');
    assert.deepEqual(await take(), ['error']);
    assert.equal(video.error.code, 4);
  });

  it('a rate set by Jellyfin is followed', async () => {
    await startPlaying();
    api.player.setPlaybackRate(1500);
    assert.equal(video.playbackRate, 1.5);
    assert.deepEqual(await take(), ['ratechange']);
    now += 400;
    assert.ok(Math.abs(video.currentTime - 1.6) < 0.001, String(video.currentTime));
  });

  it('a rate keeps across loads, as mpv keeps it', async () => {
    await startPlaying();
    video.playbackRate = 1.05;
    load('https://media/stream?n=2');
    assert.equal(video.playbackRate, 1.05);
  });

  it('the duration comes from updateDuration', () => {
    api.player.updateDuration(237936);
    assert.equal(video.duration, 237.936);
  });

  it('wrapper never throws its own errors and keeps the original ones', async () => {
    const failing = fakeApi();
    const boom = new Error('native load failed');
    failing.player.load = () => { throw boom; };
    globalThis.api = failing;
    OWP.nativePlayer.reset();
    OWP.nativePlayer.getVideo();
    assert.throws(() => failing.player.load('u', null, null), error => error === boom);
    assert.equal(OWP.nativePlayer.getVideo().currentSrc, 'u');
  });

  it('a second init does not connect twice', () => {
    const modulePath = require.resolve('../utils/native-player.js');
    const original = api.player.load.__owpOriginal;
    delete require.cache[modulePath];
    require('../utils/native-player.js');
    OWP.nativePlayer.getVideo();
    for (const name of ['playing', 'paused', 'positionUpdate', 'seeking']) {
      assert.equal(api.player[name].callbacks.length, 1, name);
    }
    assert.equal(api.player.load.__owpOriginal, original);
    assert.equal(typeof original, 'function');
    assert.equal(original.__owpOriginal, undefined);
  });

  // Seen on the real clients (owp-pr/dev-tools/jellium/prueba-20261123): Jellium
  // tells nothing of a pause asked while it loads, and Jellyfin Desktop tells it
  // half a second late while it buffers. The call itself is what counts.
  it('a pause from the player controls while loading holds, as Jellium tells none', async () => {
    load();
    api.player.paused();
    assert.deepEqual(await take(), ['play']);
    api.player.updateDuration(237936);
    api.player.pause();
    assert.deepEqual(await take(), ['pause']);
    assert.equal(video.paused, true);
    api.player.positionUpdate(0);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['loadeddata', 'canplay']);
    assert.equal(video.paused, true);
  });

  it('a pause from the player controls holds at once, before the client tells it', async () => {
    await startPlaying();
    now += 25;
    api.player.pause();
    assert.deepEqual(await take(), ['pause']);
    assert.equal(video.paused, true);
    const at = video.currentTime;
    assert.ok(Math.abs(at - 1.025) < 0.001, String(at));
    now += 480;
    api.player.paused();
    assert.deepEqual(await take(), []);
    assert.equal(video.currentTime, at);
  });

  it('a play from the player controls fires play once, and playing when the client confirms', async () => {
    await startPlaying();
    api.player.pause();
    api.player.paused();
    await take();
    api.player.play();
    assert.deepEqual(await take(), ['play']);
    api.player.playing();
    assert.deepEqual(await take(), ['playing']);
  });

  it("OWP's own pause and play reach the player once and fire once", async () => {
    await startPlaying();
    video.pause();
    assert.deepEqual(await take(), ['pause']);
    video.play();
    assert.deepEqual(await take(), ['play']);
    assert.deepEqual(calls('pause'), [[]]);
    assert.deepEqual(calls('play'), [[]]);
  });

  it('a pause while buffering ends the buffering, so the room sees a pause', async () => {
    await startPlaying();
    api.player.buffering(20);
    assert.deepEqual(await take(), ['waiting']);
    api.player.pause();
    assert.deepEqual(await take(), ['canplay', 'pause']);
    assert.equal(video.readyState, 4);
    assert.equal(video.paused, true);
    api.player.buffering(100);
    api.player.paused();
    assert.deepEqual(await take(), []);
  });

  it('a stall inferred without the buffering signal also ends with a pause', async () => {
    await startPlaying();
    now += 900;
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), ['waiting']);
    api.player.paused();
    assert.deepEqual(await take(), ['canplay', 'pause']);
    now += 5000;
    OWP.nativePlayer.checkStall();
    assert.deepEqual(await take(), []);
  });

  // Jellium tells the target position first and the seeking signal right after.
  it("Jellium's seeking signal after its seek already ended is that same seek", async () => {
    await startPlaying();
    now += 100;
    api.player.seekTo(6271);
    now += 2;
    api.player.positionUpdate(6271);
    now += 1;
    api.player.seeking();
    now += 100;
    api.player.positionUpdate(6291);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['seeking', 'seeked']);
    assert.equal(video.seeking, false);
  });

  it('a seeking signal well after the last seek is a seek of its own', async () => {
    await startPlaying();
    now += 50;
    api.player.positionUpdate(90000);
    now += 1;
    api.player.seeking();
    now += 50;
    api.player.positionUpdate(90050);
    assert.deepEqual((await take()).filter(type => type !== 'timeupdate'), ['seeking', 'seeked']);
    assert.ok(Math.abs(video.currentTime - 90.05) < 0.01, String(video.currentTime));
  });

  it('a play after the end is no longer ended once the client plays', async () => {
    await startPlaying();
    api.player.finished();
    await take();
    assert.equal(video.ended, true);
    api.player.play();
    api.player.playing();
    assert.deepEqual(await take(), ['play', 'playing']);
    assert.equal(video.ended, false);
  });

  it('buffered reads the ranges Jellyfin Desktop reports by signal', async () => {
    await startPlaying();
    api.player.bufferedRangesUpdated([]);
    assert.equal(video.buffered.length, 0);
    api.player.bufferedRangesUpdated([{ end: 2379163333, start: 0 }]);
    assert.equal(video.buffered.length, 1);
    assert.equal(video.buffered.start(0), 0);
    assert.ok(Math.abs(video.buffered.end(0) - 237.9163333) < 1e-6, String(video.buffered.end(0)));
    globalThis._bufferedRanges = [{ start: 0, end: 300000000 }];
    try {
      assert.equal(video.buffered.end(0), 30);
    } finally {
      delete globalThis._bufferedRanges;
    }
    load('https://media/stream?n=2');
    assert.equal(video.buffered.length, 0);
  });
});

describe('an mpv player whose calls cannot be wrapped', () => {
  it('takes the first signal of an item as its load', async () => {
    const frozen = fakeApi();
    Object.freeze(frozen.player);
    globalThis.api = frozen;
    addContainer(document);
    const video = OWP.nativePlayer.getVideo();
    const seen = [];
    ['loadeddata', 'canplay', 'play', 'playing'].forEach(type => video.addEventListener(type, () => seen.push(type)));
    frozen.player.playing();
    await new Promise(resolve => setTimeout(resolve, 5));
    assert.deepEqual(seen, ['loadeddata', 'canplay', 'play', 'playing']);
    assert.equal(video.currentSrc, 'mpv:1');
    frozen.player.canceled();
    frozen.player.playing();
    assert.equal(video.currentSrc, 'mpv:2');
  });
});
