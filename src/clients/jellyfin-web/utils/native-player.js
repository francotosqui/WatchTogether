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

  class NativeVideo extends EventTarget {
    constructor(container, api) {
      super();
      this.container = container;
      this.api = api;
    }
  }

  const playerApi = () => {
    const player = window.api?.player;
    return player && typeof player.positionUpdate?.connect === 'function' ? player : null;
  };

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
  };

  OWP.nativePlayer = { getVideo, reset, NativeVideo };
})();
