// A desktop client that plays with mpv, driven through its Chromium
// debugging port: Jellium Desktop (CEF) or Jellyfin Desktop (Qt WebEngine).
// Playwright's connectOverCDP hangs on Jellium's CEF, so this is a minimal
// CDP client: Runtime.evaluate for the page and Input for the mouse.
// The client runs in a container (owp-pr/dev-tools/jellium/owp-jellium.sh).
const { expect } = require('@playwright/test');
const { PASSWORD } = require('./helpers');

const JELLIUM_CDP = process.env.OWP_JELLIUM_CDP || '';

const pageTarget = async (cdpUrl, match) => {
  const targets = await (await fetch(`${cdpUrl}/json/list`)).json();
  return targets.find(entry => entry.type === 'page' && match(entry.url)) || null;
};

async function connectJellium(cdpUrl = JELLIUM_CDP) {
  const target = await pageTarget(cdpUrl, url => url.includes('/web/'));
  if (!target) throw new Error('The desktop client has no Jellyfin page open');
  return openPage(target);
}

async function openPage(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error('Jellium debugging connection failed'));
  });
  let lastId = 0;
  const pending = new Map();
  socket.onmessage = (message) => {
    const data = JSON.parse(message.data);
    const entry = pending.get(data.id);
    if (!entry) return;
    pending.delete(data.id);
    if (data.error) entry.reject(new Error(data.error.message));
    else entry.resolve(data.result);
  };
  const send = (method, params = {}) => new Promise((resolve, reject) => {
    const id = ++lastId;
    pending.set(id, { resolve, reject });
    socket.send(JSON.stringify({ id, method, params }));
  });
  // Like page.evaluate: the function runs in the page, with one JSON argument.
  const evaluate = async (fn, arg) => {
    const result = await send('Runtime.evaluate', {
      expression: `(${fn})(${JSON.stringify(arg ?? null)})`,
      awaitPromise: true,
      returnByValue: true
    });
    if (result.exceptionDetails) {
      throw new Error(`Jellium: ${result.exceptionDetails.exception?.description || result.exceptionDetails.text}`);
    }
    return result.result.value;
  };
  return { evaluate, send, close: () => socket.close() };
}

async function until(jellium, fn, arg, { timeout = 30_000, message } = {}) {
  await expect.poll(() => jellium.evaluate(fn, arg).catch(() => false), { timeout, message }).toBeTruthy();
}

async function jelliumLogin(jellium, username) {
  // Still signed in from an earlier run: go on from home.
  const signedIn = await jellium.evaluate(async () => {
    try {
      return (await window.ApiClient?.getCurrentUser?.())?.Name || null;
    } catch {
      return null;
    }
  });
  if (signedIn === username) {
    await jellium.evaluate(() => { location.hash = '#/home'; });
    await until(jellium, () => window.OpenWatchParty?.state?.ws?.readyState === 1, null, { message: 'OWP connection' });
    return;
  }
  await jellium.evaluate(() => { location.hash = '#/login'; });
  // Jellyfin keeps hidden copies of pages: only the visible one counts.
  await until(jellium, () => {
    const name = document.querySelector('.page:not(.hide) #txtManualName');
    return Boolean(name && name.offsetParent !== null);
  }, null, { message: 'Jellium login form' });
  await jellium.evaluate(({ username, password }) => {
    const set = (selector, value) => {
      const input = document.querySelector(`.page:not(.hide) ${selector}`);
      input.value = value;
      input.dispatchEvent(new Event('input', { bubbles: true }));
      input.dispatchEvent(new Event('change', { bubbles: true }));
    };
    set('#txtManualName', username);
    set('#txtManualPassword', password);
    document.querySelector('.page:not(.hide) #txtManualPassword').closest('form').requestSubmit();
  }, { username, password: PASSWORD });
  await until(jellium, () => location.hash.startsWith('#/home'), null, { message: 'Jellium home' });
  await until(jellium, () => window.OpenWatchParty?.state?.ws?.readyState === 1, null, { message: 'Jellium OWP connection' });
}

async function jelliumFindMovieId(jellium, name) {
  const id = await jellium.evaluate(async (movieName) => {
    const api = window.ApiClient;
    const result = await api.getItems(api.getCurrentUserId(), { searchTerm: movieName, includeItemTypes: 'Movie', recursive: true });
    return (result.Items || []).find(item => item.Name === movieName)?.Id || null;
  }, name);
  if (!id) throw new Error(`Movie not found from Jellium: ${name}`);
  return id;
}

async function jelliumVideoState(jellium) {
  return jellium.evaluate(() => {
    const owp = window.OpenWatchParty;
    const video = owp.utils.getVideo();
    return video ? {
      native: video instanceof owp.nativePlayer.NativeVideo,
      paused: video.paused,
      time: video.currentTime,
      readyState: video.readyState,
      rate: video.playbackRate
    } : null;
  });
}

async function waitForJelliumPlaying(jellium) {
  await until(jellium, () => {
    const owp = window.OpenWatchParty;
    const video = owp.utils.getVideo();
    return Boolean(video && video instanceof owp.nativePlayer.NativeVideo && !video.paused && video.readyState >= 2);
  }, null, { message: 'Jellium playing with mpv' });
}

async function jelliumStartPlayback(jellium, itemId) {
  await jellium.evaluate((id) => { location.hash = `#/details?id=${id}`; }, itemId);
  await until(jellium, (id) => {
    const page = [...document.querySelectorAll('.page:not(.hide)')]
      .find(candidate => candidate.querySelector(`.mainDetailButtons [data-id="${id}"]`));
    const button = page?.querySelector('.mainDetailButtons .btnPlay:not(.hide)');
    if (!button) return false;
    button.click();
    return true;
  }, itemId, { message: 'Jellium play button' });
  await waitForJelliumPlaying(jellium);
}

async function jelliumOwpState(jellium) {
  return jellium.evaluate(() => {
    const state = window.OpenWatchParty.state;
    return {
      inRoom: state.inRoom,
      roomId: state.roomId,
      isHost: state.isHost,
      clientId: state.clientId,
      participants: state.participants,
      syncStatus: state.syncStatus,
      wsState: state.ws ? state.ws.readyState : 0
    };
  });
}

async function waitJelliumInRoom(jellium, expected = true) {
  await expect.poll(async () => (await jelliumOwpState(jellium)).inRoom, { timeout: 30_000 }).toBe(expected);
}

// Real pointer moves bring Jellyfin's player controls back.
async function jelliumRevealOsd(jellium) {
  for (const [x, y] of [[600, 330], [640, 360]]) {
    await jellium.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x, y });
  }
}

const HEADER_BUTTON = () => ['#owp-header-btn-modern', '#owp-header-btn-legacy']
  .map(selector => document.querySelector(selector))
  .find(button => button && button.offsetParent !== null) || null;

// Over the player, the panel opens once Jellyfin shows its player page (a
// page change closes the panel) and the controls are up; like the
// browser's clickRoomBar, the click is repeated until the panel stays open.
async function jelliumOpenPanel(jellium, { overPlayer = true } = {}) {
  if (overPlayer) {
    await until(jellium, () => location.hash.startsWith('#/video'), null, { message: 'Jellium player page' });
  }
  await expect(async () => {
    if (overPlayer) await jelliumRevealOsd(jellium);
    await until(jellium, `() => Boolean((${HEADER_BUTTON})())`, null, { timeout: 5_000, message: 'Jellium Watch Party button' });
    const open = await jellium.evaluate(`async () => {
      const panel = document.querySelector('#owp-panel');
      if (panel.classList.contains('hide')) (${HEADER_BUTTON})().click();
      await new Promise(resolve => setTimeout(resolve, 500));
      return !panel.classList.contains('hide');
    }`);
    expect(open).toBe(true);
  }).toPass({ timeout: 30_000 });
}

// "Create room" must be enabled while mpv plays: that is the bug this fixes.
async function jelliumCreateRoom(jellium) {
  await jelliumOpenPanel(jellium);
  await until(jellium, () => {
    const button = document.querySelector('#owp-btn-create');
    return Boolean(button && !button.disabled);
  }, null, { message: 'Jellium create room button enabled' });
  await jellium.evaluate(() => document.querySelector('#owp-btn-create').click());
  await waitJelliumInRoom(jellium, true);
}

async function jelliumJoinRoom(jellium, roomId) {
  await jellium.evaluate(() => { location.hash = '#/home'; });
  // OWP notices a closed player on its next check (every 2 s) and leaves the
  // room then: a person takes longer than that to join the next one.
  await until(jellium, () => !window.OpenWatchParty.utils.getVideo()
    && !window.OpenWatchParty._lifecycle.hadVideoElement, null, { message: 'Jellium player closed' });
  await jelliumOpenPanel(jellium, { overPlayer: false });
  await until(jellium, (id) => {
    const button = document.querySelector(`.owp-room-item .owp-btn[data-room-id="${id}"]`);
    if (!button) return false;
    button.click();
    return true;
  }, roomId, { message: 'Jellium room in the list' });
  await waitForJelliumPlaying(jellium);
  await waitJelliumInRoom(jellium, true);
}

// Records what OWP sends to the room and how often the video's rate changes.
// Works the same in a browser page (Playwright) and in Jellium (CDP).
function installRecorder() {
  const owp = window.OpenWatchParty;
  if (window.__owpRecord) {
    window.__owpRecord.rates ||= [];
    return;
  }
  const record = window.__owpRecord = { sent: [], rateChanges: 0, rates: [], watched: null };
  const send = owp.actions.send;
  owp.actions.send = (type, payload) => {
    record.sent.push({ type, payload, at: Date.now() });
    return send(type, payload);
  };
  // Each speed change with the drift OWP saw when it made it.
  const onRate = () => {
    record.rateChanges++;
    const video = owp.utils.getVideo();
    record.rates.push({ at: Date.now(), rate: video?.playbackRate, drift: owp.state.currentDrift });
  };
  setInterval(() => {
    const video = owp.utils.getVideo();
    if (video && video !== record.watched) {
      record.watched?.removeEventListener('ratechange', onRate);
      video.addEventListener('ratechange', onRate);
      record.watched = video;
    }
  }, 200);
}

function readRecorder() {
  const record = window.__owpRecord;
  return record ? {
    sent: record.sent.map(({ type, payload, at }) => ({ type, action: payload?.action || '', at })),
    rateChanges: record.rateChanges,
    rates: (record.rates || []).slice(-40)
  } : null;
}

module.exports = {
  JELLIUM_CDP,
  connectJellium,
  until,
  jelliumLogin,
  jelliumFindMovieId,
  jelliumVideoState,
  waitForJelliumPlaying,
  jelliumStartPlayback,
  jelliumOwpState,
  waitJelliumInRoom,
  jelliumRevealOsd,
  jelliumOpenPanel,
  jelliumCreateRoom,
  jelliumJoinRoom,
  installRecorder,
  readRecorder
};
