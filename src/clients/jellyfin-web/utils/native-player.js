// Desktop clients that play with mpv (Jellium Desktop, Jellyfin Desktop) draw
// the video outside the page: there is no <video>, only an empty
// .videoPlayerContainer. Their player is reached through window.api.player,
// the API of Jellyfin Media Player. This module stands in for the <video>
// that OWP reads and drives, so the rest of OWP works unchanged.
(() => {
  const OWP = window.OpenWatchParty = window.OpenWatchParty || {};

  const SIGNALS = ['playing', 'paused', 'seeking', 'positionUpdate', 'updateDuration',
    'finished', 'stopped', 'canceled', 'error', 'buffering', 'bufferedRangesUpdated'];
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
    seekFrom: 0,        // where playback was when the seek started
    seekStartedAt: 0,
    seekEndedAt: 0,
    stalled: false,     // playing without progress (buffering)
    position: 0,        // seconds, as of positionAt
    positionAt: 0,
    reported: 0,        // the last position the client reported
    rate: 1,
    duration: NaN,
    src: '',
    error: null,
    ranges: null,       // loaded ranges the client reported by signal (ticks)
    hasMedia: false,    // an item was loaded and not stopped
    seenLoad: false,    // this module saw a load or a stop: later items come with a load
    awaitingPlay: false, // loaded paused: the first playing is a play
    waitingPlaying: false, // a play waits for the client to confirm it
    lastTimeupdateAt: 0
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

  // A seek to target, from where playback is. The same seek again (OWP's
  // setter, then the wrapped call, rounded to the millisecond) keeps where
  // it started; a new target while seeking starts from the previous one.
  const startSeek = (target) => {
    if (!model.seeking) model.seekFrom = estimatedPosition();
    else if (Math.round(target * 1000) !== Math.round(model.seekTarget * 1000)) model.seekFrom = model.seekTarget;
    model.seeking = true;
    model.seekTarget = target;
    model.seekStartedAt = nowMs();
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

    // The loaded ranges, in ticks (100 ns): Jellium keeps them in
    // window._bufferedRanges, Jellyfin Desktop reports them by signal.
    get buffered() {
      const ranges = Array.isArray(window._bufferedRanges) ? window._bufferedRanges : (model.ranges || []);
      return timeRanges(ranges
        .filter(range => Number.isFinite(range?.start) && Number.isFinite(range?.end))
        .map(range => ({ start: range.start / 1e7, end: range.end / 1e7 })));
    }

    closest(selector) { return this.container.closest(selector); }

    // The wrapped call applies it again, which then changes nothing.
    play() {
      applyPlay(this);
      callPlayer('play');
      return Promise.resolve();
    }

    pause() {
      applyPause(this);
      callPlayer('pause');
    }

    _beginSeek(target) {
      const wasSeeking = model.seeking;
      startSeek(target);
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

  // The video OWP sees now, if any; signals update the model either way.
  const currentVideo = () => getVideo();
  const emitTo = (video, types) => {
    if (video) types.forEach(type => video._emit(type));
  };
  const emit = (...types) => emitTo(currentVideo(), types);

  // A pause or a play asked of the player, by OWP or by Jellyfin's controls,
  // holds at once: the clients tell it late (Jellyfin Desktop while it
  // buffers) or not at all (Jellium while it loads).
  const applyPause = (video = currentVideo()) => {
    if (model.paused) return;
    rebase();
    model.paused = true;
    model.waitingPlaying = false;
    const types = [];
    // A paused <video> goes on loading and then can play; a paused mpv tells
    // no such moment, so the pause ends the wait.
    if (model.stalled) {
      model.stalled = false;
      types.push('canplay');
    }
    types.push('pause');
    emitTo(video, types);
  };

  const applyPlay = (video = currentVideo()) => {
    if (!model.paused) return;
    rebase();
    model.paused = false;
    model.waitingPlaying = true;
    emitTo(video, ['play']);
  };

  // Ends loading: the item plays, or reported where it is (then it stays
  // paused if it was loaded paused).
  const markLoaded = (playing) => {
    model.loaded = true;
    model.positionAt = nowMs();
    const types = ['loadeddata', 'canplay'];
    if (playing && model.paused && model.awaitingPlay) {
      model.paused = false;
      types.push('play');
    }
    if (!model.paused) types.push('playing');
    model.awaitingPlay = false;
    model.waitingPlaying = false;
    emit(...types);
  };

  const onLoad = (args) => {
    const [url, options] = args;
    const hadMedia = model.hasMedia;
    const autoplay = Boolean(options?.autoplay);
    model.loaded = false;
    model.hasMedia = true;
    model.seenLoad = true;
    model.ended = false;
    model.seeking = false;
    model.stalled = false;
    model.error = null;
    model.ranges = null;
    model.duration = NaN;
    model.src = typeof url === 'string' ? url : String(url ?? '');
    model.position = Math.max(0, Number(options?.startMilliseconds) || 0) / 1000;
    model.reported = model.position;
    model.positionAt = nowMs();
    model.lastTimeupdateAt = 0;
    // As a <video> given a new source: emptied, paused, then played again.
    const types = hadMedia ? ['emptied'] : [];
    if (autoplay && (model.paused || hadMedia)) types.push('play');
    model.paused = !autoplay;
    model.awaitingPlay = !autoplay;
    model.waitingPlaying = autoplay;
    emit(...types);
  };

  // Whether an item is loaded. Its first signal counts as its load when this
  // module could not have seen the load: the player is frozen (no wrapper),
  // or the item started before this module found window.api or before it
  // was loaded again. A position only comes while the item plays (or seeks),
  // so an item taken from one plays. After a stop seen here, the next item
  // comes with a load.
  let loadCount = 0;
  const ensureMedia = () => {
    if (model.hasMedia) return true;
    if (hook?.wrapped.load && model.seenLoad) return false;
    loadCount++;
    Object.assign(model, { hasMedia: true, loaded: false, ended: false, src: `mpv:${loadCount}`, awaitingPlay: true });
    return 'adopted';
  };

  const onRateCall = (args) => {
    const rate = Math.round(Number(args[0])) / 1000;
    if (!Number.isFinite(rate) || rate <= 0) return;
    if (Math.abs(rate - model.rate) < constants().NATIVE_RATE_EPSILON) return;
    rebase();
    model.rate = rate;
    emit('ratechange');
  };

  // Calls to the player that OWP also needs to know about, from whoever
  // makes them (OWP, Jellyfin's player, the client's own controls).
  const onCall = (name, args) => {
    if (name === 'load') onLoad(args);
    else if (name === 'seekTo') {
      const target = Number(args[0]) / 1000;
      const video = currentVideo();
      if (Number.isFinite(target) && video) video._beginSeek(target);
      else if (Number.isFinite(target)) startSeek(target);
    } else if (name === 'setPlaybackRate') onRateCall(args);
    else if (name === 'pause' && model.hasMedia) applyPause();
    else if (name === 'play' && model.hasMedia) applyPlay();
  };

  // mpv reports the time of the frame on screen, a step of one frame, and the
  // report reaches the page a few ms late: taken as is, the position jumps by
  // tens of ms and OWP keeps correcting the speed. While playing steadily each
  // report moves the estimate a share of the way (NATIVE_SMOOTH_GAIN); after
  // a seek, a stall, a pause or a far report, the report is taken as is.
  const smoothedPosition = (position, wasSeeking) => {
    const steady = model.loaded && !model.paused && !model.stalled && !wasSeeking && model.positionAt
      && nowMs() - model.positionAt < constants().NATIVE_STALL_MS;
    if (!steady) return position;
    const estimate = estimatedPosition();
    const difference = position - estimate;
    if (Math.abs(difference) > constants().NATIVE_SMOOTH_MAX_SEC) return position;
    return estimate + difference * constants().NATIVE_SMOOTH_GAIN;
  };

  const onPosition = (ms) => {
    const position = Number(ms) / 1000;
    if (!Number.isFinite(position)) return;
    const media = ensureMedia();
    if (!media) {
      model.position = position;
      model.positionAt = nowMs();
      return;
    }
    const types = [];
    const wasSeeking = model.seeking;
    if (wasSeeking) {
      // A position from before the seek, still on its way, is not its end:
      // the clients tell the target first (Jellium may tell the position
      // before it 1 ms after the call). A seek told only by the seeking
      // signal has no known target: the next position is where it went.
      const toTarget = Math.abs(position - model.seekTarget);
      if (model.seekTarget !== model.seekFrom) {
        if (toTarget > constants().NATIVE_SEEK_TOLERANCE_SEC) return;
        const distance = Math.abs(model.seekTarget - model.seekFrom);
        if (distance >= constants().NATIVE_SEEK_STALE_MIN_SEC
            && Math.abs(position - model.seekFrom) < toTarget) return;
      }
      model.seeking = false;
      model.seekEndedAt = nowMs();
      types.push('seeked');
    } else if (model.loaded && !hook?.wrapped.seekTo
        && Math.abs(position - estimatedPosition()) > constants().NATIVE_SEEK_JUMP_SEC) {
      types.push('seeking', 'seeked');
    }
    const advanced = Math.abs(position - model.reported) > 0.0005;
    // The same position again while playing: the clock keeps running, so a
    // client stuck there still counts as buffering.
    if (!advanced && model.loaded && !wasSeeking) return;
    model.position = smoothedPosition(position, wasSeeking);
    model.reported = position;
    model.positionAt = nowMs();
    emit(...types);
    if (!model.loaded) {
      markLoaded(media === 'adopted');
    } else if (model.stalled && advanced) {
      model.stalled = false;
      emit('canplay', 'playing');
    }
    const now = nowMs();
    if (now - (model.lastTimeupdateAt || 0) >= constants().NATIVE_TIMEUPDATE_MS) {
      model.lastTimeupdateAt = now;
      emit('timeupdate');
    }
  };

  const onPlaying = () => {
    if (!ensureMedia()) return;
    if (!model.loaded) {
      if (model.paused) model.awaitingPlay = true;
      markLoaded(true);
      return;
    }
    if (model.paused) {
      rebase();
      model.paused = false;
      model.ended = false;
      model.stalled = false;
      model.waitingPlaying = false;
      emit('play', 'playing');
      return;
    }
    const types = [];
    // Also after a play that already set it playing (a play call).
    model.ended = false;
    if (model.stalled) {
      model.stalled = false;
      model.positionAt = nowMs();
      types.push('canplay');
    }
    if (types.length || model.waitingPlaying) types.push('playing');
    model.waitingPlaying = false;
    emit(...types);
  };

  const onPaused = () => {
    // Jellium tells "paused" as it starts loading an item: not a pause.
    if (!model.loaded) return;
    applyPause();
  };

  // Buffering stops playback where the client last reported it.
  const stall = () => {
    model.position = model.reported;
    model.positionAt = nowMs();
    model.stalled = true;
    emit('waiting');
  };

  // Jellyfin Desktop also reports 100 % as the buffering ends: not a stall.
  const onBuffering = (percent) => {
    if (Number(percent) >= 100) return;
    if (!model.loaded || model.paused || model.stalled || model.seeking) return;
    stall();
  };

  const onFinished = () => {
    if (!model.hasMedia || model.ended) return;
    rebase();
    model.ended = true;
    model.stalled = false;
    const types = [];
    if (!model.paused) {
      model.paused = true;
      types.push('pause');
    }
    types.push('ended');
    emit(...types);
  };

  // As a browser stopping a <video> (Jellyfin's player pauses it, then
  // empties it): the pause comes with the video already empty.
  const onStopped = () => {
    if (!model.hasMedia) return;
    const types = [];
    model.loaded = false;
    model.hasMedia = false;
    model.seenLoad = true;
    model.seeking = false;
    model.stalled = false;
    model.ranges = null;
    model.waitingPlaying = false;
    if (!model.paused) {
      model.paused = true;
      types.push('pause');
    }
    types.push('emptied');
    emit(...types);
  };

  const onError = (message) => {
    model.error = { code: 4, message: String(message ?? '') };
    emit('error');
  };

  const onSignal = (name, args) => {
    if (name === 'positionUpdate') onPosition(args[0]);
    else if (name === 'playing') onPlaying();
    else if (name === 'paused') onPaused();
    else if (name === 'seeking') {
      // Jellium tells the target position first and then seeking: a seeking
      // signal right after a seek ended is that same seek.
      const echo = nowMs() - model.seekEndedAt < constants().NATIVE_SEEK_ECHO_MS;
      if (!model.seeking && !echo) onCall('seekTo', [estimatedPosition() * 1000]);
    } else if (name === 'buffering') onBuffering(args[0]);
    else if (name === 'bufferedRangesUpdated') {
      if (Array.isArray(args[0])) model.ranges = args[0];
    }
    else if (name === 'finished') onFinished();
    else if (name === 'stopped' || name === 'canceled') onStopped();
    else if (name === 'error') onError(args[0]);
    else if (name === 'updateDuration') {
      const duration = Number(args[0]) / 1000;
      if (Number.isFinite(duration) && duration > 0) model.duration = duration;
    }
  };

  // Seeks that end without a new position, and playback that stops
  // advancing (Jellium does not tell when it buffers).
  const checkStall = () => {
    const now = nowMs();
    if (model.seeking) {
      const seekingFor = now - (model.seekStartedAt || 0);
      if (seekingFor > constants().NATIVE_SEEK_TIMEOUT_MS) {
        // Ends at its target; still buffering if it was (the next position
        // that advances ends that).
        model.seeking = false;
        model.seekEndedAt = now;
        model.position = model.seekTarget;
        model.reported = model.seekTarget;
        model.positionAt = now;
        emit('seeked');
      } else if (seekingFor > constants().NATIVE_STALL_MS && model.loaded && !model.paused && !model.stalled) {
        // A slow seek (a converted stream) waits for data, as a <video> does.
        model.stalled = true;
        emit('waiting');
      }
      return;
    }
    if (!model.loaded || model.paused || model.seeking || model.stalled || !model.positionAt) return;
    if (now - model.positionAt <= constants().NATIVE_STALL_MS) return;
    stall();
  };

  const WRAPPED = ['load', 'seekTo', 'setPlaybackRate', 'play', 'pause'];
  // A player that cannot carry the mark (frozen) is remembered here.
  const hooks = new WeakMap();
  let hook = null;

  // Listens to the player's signals and wraps the calls OWP needs to see,
  // once per player; a later load of this module only replaces where they go.
  const attach = (player) => {
    let found = player[HOOK] || hooks.get(player);
    if (!found) {
      found = { handle: null, onCall: null, wrapped: {} };
      try {
        Object.defineProperty(player, HOOK, { value: found, configurable: true });
      } catch (e) {
        hooks.set(player, found);
      }
      const current = found;
      SIGNALS.forEach(name => {
        if (typeof player[name]?.connect !== 'function') return;
        player[name].connect((...args) => {
          try {
            current.handle?.(name, args);
          } catch (err) {
            console.error('[OpenWatchParty] mpv player signal failed:', name, err);
          }
        });
      });
      WRAPPED.forEach(name => {
        const original = player[name];
        if (typeof original !== 'function') return;
        const wrapper = function (...args) {
          try {
            current.onCall?.(name, args);
          } catch (err) {
            console.error('[OpenWatchParty] mpv player call failed:', name, err);
          }
          return original.apply(this, args);
        };
        wrapper.__owpOriginal = original;
        try {
          player[name] = wrapper;
        } catch (e) { /* a frozen player keeps its methods */ }
        current.wrapped[name] = player[name] === wrapper;
      });
    }
    found.handle = onSignal;
    found.onCall = onCall;
    hook = found;
  };

  const ensureStallCheck = () => {
    if (OWP.timers.count('native') === 0) OWP.timers.setInterval(checkStall, 250, 'native');
  };

  let attaching = false;
  const getVideo = () => {
    const player = playerApi();
    if (!player) return null;
    if (!attaching && hook !== (player[HOOK] || hooks.get(player))) {
      attaching = true;
      try { attach(player); } finally { attaching = false; }
    }
    ensureStallCheck();
    const container = document.querySelector('.videoPlayerContainer');
    if (!container || container.querySelector('video')) return null;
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
    hook = null;
  };

  OWP.nativePlayer = { getVideo, reset, checkStall, NativeVideo };
})();
