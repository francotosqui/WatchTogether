// window.api of the desktop clients that play with mpv (Jellium Desktop,
// Jellyfin Desktop), for the tests of utils/native-player.js.

const SIGNALS = ['playing', 'paused', 'seeking', 'positionUpdate', 'updateDuration',
  'finished', 'stopped', 'canceled', 'error', 'buffering', 'bufferedRangesUpdated'];
const METHODS = ['load', 'seekTo', 'play', 'pause', 'setPlaybackRate', 'stop'];

// A Qt-style signal as window.api.player exposes them: callable to emit.
const signal = () => {
  const callbacks = [];
  const emit = (...args) => callbacks.slice().forEach(callback => callback(...args));
  emit.connect = callback => { callbacks.push(callback); };
  emit.disconnect = callback => {
    const index = callbacks.indexOf(callback);
    if (index >= 0) callbacks.splice(index, 1);
  };
  emit.callbacks = callbacks;
  return emit;
};

// window.api as Jellium and Jellyfin Desktop expose it, recording the calls.
const fakeApi = ({ signals = SIGNALS } = {}) => {
  const calls = [];
  const player = { calls };
  signals.forEach(name => { player[name] = signal(); });
  METHODS.forEach(name => {
    player[name] = function (...args) { calls.push([name, ...args]); };
  });
  return { player };
};

const addContainer = (doc) => {
  const container = doc.createElement('div');
  container.classList.add('videoPlayerContainer');
  doc.body.insertBefore(container, doc.body.firstChild);
  return container;
};

module.exports = { fakeApi, addContainer, signal, SIGNALS, METHODS };
