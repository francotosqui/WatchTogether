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

