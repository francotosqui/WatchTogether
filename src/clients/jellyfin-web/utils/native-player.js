// Desktop clients that play with mpv (Jellium Desktop, Jellyfin Desktop) draw
// the video outside the page: there is no <video>, only an empty
// .videoPlayerContainer. Their player is reached through window.api.player,
// the API of Jellyfin Media Player. This module stands in for the <video>
// that OWP reads and drives, so the rest of OWP works unchanged.
(() => {
  const OWP = window.OpenWatchParty = window.OpenWatchParty || {};

  const SIGNALS = ['playing', 'paused', 'seeking', 'positionUpdate', 'updateDuration',
    'finished', 'stopped', 'canceled', 'error', 'buffering'];
  // Marks a player this module already listens to, so that a second load of
  // the module (the loader runs again) takes over instead of listening twice.
  const HOOK = '__owpNativePlayer';

  let videos = new WeakMap();

  // What the client last told about its playback. One per page: signals can
  // come before OWP asks for the video, and every container shows the same
  // player.
  const createModel = () => ({
    loaded: false,      // the current item played or reported a position
    paused: true,
    ended: false,
    seeking: false,
    seekTarget: 0,
    seekStartedAt: 0,
    stalled: false,     // playing without progress (buffering)
    position: 0,        // seconds, as of positionAt
    positionAt: 0,
    rate: 1,
    duration: NaN,
    src: '',
    error: null
  });
  let model = createModel();

  const utils = () => OWP.utils;
  const constants = () => OWP.constants;
  const nowMs = () => utils().nowMs();

  const playerApi = () => {
    const player = window.api?.player;
    return player && typeof player.positionUpdate?.connect === 'function' ? player : null;
  };

  const callPlayer = (method, ...args) => {
    const player = playerApi();
    if (typeof player?.[method] !== 'function') return;
    try {
      player[method](...args);
    } catch (err) {
      console.error('[OpenWatchParty] mpv player call failed:', method, err);
    }
  };

  // Where playback is now, from the last position and the time since, for at
  // most NATIVE_STALL_MS: past that the client has stopped telling.
  const estimatedPosition = () => {
    if (model.seeking) return model.seekTarget;
    let position = model.position;
    if (!model.paused && !model.stalled && model.loaded && model.positionAt) {
      const elapsed = Math.min(Math.max(0, nowMs() - model.positionAt), constants().NATIVE_STALL_MS);
      position += elapsed / 1000 * model.rate;
    }
    return Number.isFinite(model.duration) ? Math.min(position, model.duration) : position;
  };

  // Starts counting from the current estimate (before a change of state or
  // rate), so the estimate does not jump.
  const rebase = () => {
    model.position = estimatedPosition();
    model.positionAt = nowMs();
  };

  const isConnected = (element) => (typeof element.isConnected === 'boolean'
    ? element.isConnected
    : Boolean(document.body?.contains?.(element)));

  const timeRanges = (ranges) => ({
    length: ranges.length,
    start: index => ranges[index].start,
    end: index => ranges[index].end
  });

  class NativeVideo extends EventTarget {
    constructor(container, api) {
      super();
      this.container = container;
      this.api = api;
      this.pendingEvents = [];
    }

    get currentTime() { return estimatedPosition(); }

    set currentTime(seconds) {
      const target = Number(seconds);
      if (!Number.isFinite(target)) return;
      this._beginSeek(target);
      callPlayer('seekTo', Math.round(target * 1000));
    }

    get paused() { return model.paused; }
    get ended() { return model.ended; }
    get seeking() { return model.seeking; }
    get readyState() {
      if (!model.loaded) return 0;
      return model.stalled ? 2 : 4;
    }
    get networkState() { return !model.loaded || model.stalled ? 2 : 1; }
    get duration() { return model.duration; }
    get currentSrc() { return model.src; }
    get src() { return model.src; }
    get error() { return model.error; }
    get isConnected() { return isConnected(this.container); }

    get playbackRate() { return model.rate; }

    set playbackRate(value) {
      const rate = Number(value);
      if (!Number.isFinite(rate) || rate <= 0) return;
      if (Math.abs(rate - model.rate) < constants().NATIVE_RATE_EPSILON) return;
      rebase();
      const sent = Math.round(rate * 1000);
      model.rate = sent / 1000;
      callPlayer('setPlaybackRate', sent);
      this._emit('ratechange');
    }

    // Jellium keeps the loaded ranges in ticks (100 ns); Jellyfin Desktop
    // gives none, and then nothing counts as loaded.
    get buffered() {
      const ranges = Array.isArray(window._bufferedRanges) ? window._bufferedRanges : [];
      return timeRanges(ranges
        .filter(range => Number.isFinite(range?.start) && Number.isFinite(range?.end))
        .map(range => ({ start: range.start / 1e7, end: range.end / 1e7 })));
    }

    closest(selector) { return this.container.closest(selector); }

    play() {
      callPlayer('play');
      if (model.paused) {
        rebase();
        model.paused = false;
        this._emit('play');
      }
      return Promise.resolve();
    }

    pause() {
      callPlayer('pause');
      if (!model.paused) {
        rebase();
        model.paused = true;
        this._emit('pause');
      }
    }

    _beginSeek(target) {
      const wasSeeking = model.seeking;
      model.seeking = true;
      model.seekTarget = target;
      model.seekStartedAt = nowMs();
      if (!wasSeeking) this._emit('seeking');
    }

    _onPosition(ms) {
      model.position = ms / 1000;
      model.positionAt = nowMs();
    }

    _setLoaded() {
      model.loaded = true;
    }

    // As a browser does: the state changes at once and the events follow,
    // in order, after the code that changed it. A microtask, so clearing
    // OWP's timers cannot leave events waiting.
    _emit(type) {
      this.pendingEvents.push(type);
      if (this.pendingEvents.length > 1) return;
      queueMicrotask(() => {
        const types = this.pendingEvents;
        this.pendingEvents = [];
        types.forEach(eventType => this.dispatchEvent(new Event(eventType)));
      });
    }
  }

  const onSignal = () => {};

  // Listens to the player's signals once; a later load of this module only
  // replaces where they go.
  const attach = (player) => {
    let hook = player[HOOK];
    if (!hook) {
      hook = { handle: null };
      try {
        Object.defineProperty(player, HOOK, { value: hook, configurable: true });
      } catch (e) {
        return;
      }
      SIGNALS.forEach(name => {
        if (typeof player[name]?.connect !== 'function') return;
        player[name].connect((...args) => {
          try {
            hook.handle?.(name, args);
          } catch (err) {
            console.error('[OpenWatchParty] mpv player signal failed:', name, err);
          }
        });
      });
    }
    hook.handle = onSignal;
  };

  const getVideo = () => {
    const player = playerApi();
    if (!player) return null;
    const container = document.querySelector('.videoPlayerContainer');
    if (!container || container.querySelector('video')) return null;
    attach(player);
    let video = videos.get(container);
    if (!video) {
      video = new NativeVideo(container, window.api);
      videos.set(container, video);
    }
    return video;
  };

  const reset = () => {
    videos = new WeakMap();
    model = createModel();
  };

  OWP.nativePlayer = { getVideo, reset, NativeVideo };
})();
