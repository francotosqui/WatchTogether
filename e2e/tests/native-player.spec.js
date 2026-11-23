// Watch parties with a desktop client that plays with mpv outside the page:
// Jellium Desktop or Jellyfin Desktop, driven through its debugging port
// (OWP_JELLIUM_CDP; skipped without it). The tests call it "Jellium".
// It is testclient1; the browsers are testhost and testclient2.
const { test, expect } = require('@playwright/test');
const helpers = require('./helpers');
const J = require('./jellium');

test.skip(!J.JELLIUM_CDP, 'needs Jellium Desktop: set OWP_JELLIUM_CDP');
test.describe.configure({ mode: 'serial' });

const FIRST = 'Wing It!';
const SECOND = 'Sprite Fright';

let jellium;
let browserContext;
let browserPage;
let firstId;
let secondId;

const playingItem = page => page.evaluate(() => window.OpenWatchParty.utils.getPlayingItemId());
const jelliumPlayingItem = () => jellium.evaluate(() => window.OpenWatchParty.utils.getPlayingItemId());
// The guest's own view of how far it is from the host.
const driftOf = evaluate => evaluate(() => {
  const owp = window.OpenWatchParty;
  const video = owp.utils.getVideo();
  return video ? owp.playback.expectedPosition() - video.currentTime : null;
});
const jelliumDrift = () => driftOf(fn => jellium.evaluate(fn));
const browserDrift = () => driftOf(fn => browserPage.evaluate(fn));
// The player's own pause and play button, as a person would press it.
const pressPlayPause = evaluate => evaluate(() => {
  const button = [...document.querySelectorAll('.videoOsdBottom .btnPause:not(.hide), .videoOsdBottom .btnPlay:not(.hide)')]
    .find(control => !control.closest('.page.hide'));
  if (!button) throw new Error('The active player control is not available');
  button.click();
});
const leaveJelliumRoom = () => jellium.evaluate(() => {
  if (window.OpenWatchParty.state.inRoom) window.OpenWatchParty.actions.leaveRoom();
});
const jelliumSettled = () => J.until(jellium, () => {
  const owp = window.OpenWatchParty;
  const video = owp.utils.getVideo();
  return Boolean(video && owp.state.bound && owp.state.currentVideoElement === video
    && !owp.state.isInitialSync && owp.utils.shouldSend());
}, null, { message: 'Jellium settled in the room' });

test.beforeAll(async ({ browser }) => {
  jellium = await J.connectJellium();
  await J.jelliumLogin(jellium, helpers.GUEST_USER);
  browserContext = await browser.newContext();
  browserPage = await browserContext.newPage();
  await helpers.login(browserPage, helpers.HOST_USER);
  firstId = await helpers.findMovieId(browserPage, FIRST);
  secondId = await helpers.findMovieId(browserPage, SECOND);
  await jellium.evaluate(J.installRecorder);
});

test.afterAll(async () => {
  await leaveJelliumRoom().catch(() => {});
  jellium?.close();
  await browserContext?.close();
});

test.beforeEach(async () => {
  await helpers.leaveIfInRoom(browserPage);
  await leaveJelliumRoom();
  await J.until(jellium, () => !window.OpenWatchParty.state.inRoom);
});

test('Jellium hosts: creates a room while playing and a browser guest follows', async () => {
  await J.jelliumStartPlayback(jellium, firstId);
  await J.jelliumCreateRoom(jellium);
  const room = await J.jelliumOwpState(jellium);
  expect(room.isHost).toBe(true);

  await helpers.joinRoomFromHeader(browserPage, room.roomId);
  await helpers.waitForSettled(browserPage);
  await expect.poll(async () => Math.abs(await browserDrift()), { timeout: 20_000 }).toBeLessThan(0.5);

  await jelliumSettled();
  await pressPlayPause(fn => jellium.evaluate(fn));
  await helpers.waitForPaused(browserPage);

  await new Promise(resolve => setTimeout(resolve, 2500));
  await pressPlayPause(fn => jellium.evaluate(fn));
  await helpers.waitForPlaying(browserPage);

  // Jellyfin's player seeks through window.api.player.seekTo.
  const target = Math.round(((await J.jelliumVideoState(jellium)).time + 60) * 1000);
  await new Promise(resolve => setTimeout(resolve, 2500));
  await jellium.evaluate(ms => window.api.player.seekTo(ms), target);
  await expect.poll(async () => Math.abs((await helpers.videoState(browserPage)).time - target / 1000), { timeout: 20_000 })
    .toBeLessThan(1.5);
});

test('Browser hosts: Jellium joins, follows pause, play and seek', async () => {
  await helpers.startPlayback(browserPage, firstId);
  await helpers.waitForSettled(browserPage);
  await helpers.createRoom(browserPage);
  const room = await helpers.owpState(browserPage);

  const sentBefore = (await jellium.evaluate(J.readRecorder)).sent.length;
  await J.jelliumJoinRoom(jellium, room.roomId);
  await jelliumSettled();
  await expect.poll(async () => Math.abs(await jelliumDrift()), { timeout: 30_000 }).toBeLessThan(0.5);

  await helpers.togglePlayback(browserPage);
  await expect.poll(async () => (await J.jelliumVideoState(jellium)).paused, { timeout: 15_000 }).toBe(true);
  await new Promise(resolve => setTimeout(resolve, 2500));
  await helpers.togglePlayback(browserPage);
  await expect.poll(async () => (await J.jelliumVideoState(jellium)).paused, { timeout: 15_000 }).toBe(false);

  await new Promise(resolve => setTimeout(resolve, 2500));
  const target = await browserPage.evaluate(() => {
    const video = document.querySelector('video');
    video.currentTime += 60;
    return video.currentTime;
  });
  await expect.poll(async () => Math.abs((await J.jelliumVideoState(jellium)).time - target), { timeout: 20_000 })
    .toBeLessThan(1.5);
  await expect.poll(async () => Math.abs(await jelliumDrift()), { timeout: 30_000 }).toBeLessThan(0.5);

  // No pause, seek or buffering of its own went to the room.
  const own = (await jellium.evaluate(J.readRecorder)).sent.slice(sentBefore)
    .filter(entry => entry.type === 'player_event');
  expect(own).toEqual([]);
});

test('Jellium guest corrects drift by speed, and the sync adjustment moves it', async () => {
  await helpers.startPlayback(browserPage, firstId);
  await helpers.waitForSettled(browserPage);
  await helpers.createRoom(browserPage);
  await J.jelliumJoinRoom(jellium, (await helpers.owpState(browserPage)).roomId);
  await jelliumSettled();
  await expect.poll(async () => Math.abs(await jelliumDrift()), { timeout: 30_000 }).toBeLessThan(0.15);

  const ratesBefore = (await jellium.evaluate(J.readRecorder)).rateChanges;
  // Behind the host by 1.5 s, on its own (a guest's seek is not sent).
  await jellium.evaluate(() => {
    const video = window.OpenWatchParty.utils.getVideo();
    window.OpenWatchParty.utils.suppress();
    video.currentTime -= 1.5;
  });
  await expect.poll(async () => (await J.jelliumVideoState(jellium)).rate, { timeout: 10_000 }).toBeGreaterThan(1);
  await expect.poll(async () => Math.abs(await jelliumDrift()), { timeout: 20_000 }).toBeLessThan(0.1);
  expect((await jellium.evaluate(J.readRecorder)).rateChanges).toBeGreaterThan(ratesBefore);

  // The sync adjustment: one step of 0.5 s toward the host. It moves only
  // within what the client reports loaded (Jellium and Jellyfin Desktop 2.1
  // both report it; a client that does not leaves it unavailable).
  const reportsLoaded = await jellium.evaluate(() => window.OpenWatchParty.utils.getVideo().buffered.length > 0);
  if (!reportsLoaded) {
    expect(await jellium.evaluate(() => window.OpenWatchParty.playback.nudgeState().kind)).not.toBe('behind');
    test.info().annotations.push({ type: 'note', description: 'no loaded ranges reported: sync adjustment unavailable' });
    return;
  }
  await jellium.evaluate(() => {
    const video = window.OpenWatchParty.utils.getVideo();
    window.OpenWatchParty.utils.suppress();
    video.currentTime -= 1.0;
  });
  await J.until(jellium, () => !window.OpenWatchParty.utils.getVideo().seeking);
  await J.until(jellium, () => ['behind', 'ahead'].includes(window.OpenWatchParty.playback.nudgeState().kind), null,
    { message: 'sync adjustment available' });
  const moved = await jellium.evaluate(() => window.OpenWatchParty.playback.nudge().moved);
  expect(moved).toBeCloseTo(0.5, 2);
});

// A low streaming quality, as a person would pick in Jellyfin's playback
// settings: the server converts the video (HLS) and mpv plays that.
const limitJelliumQuality = limit => jellium.evaluate((bitrate) => {
  for (const inNetwork of ['true', 'false']) {
    if (bitrate) {
      localStorage.setItem(`enableautobitratebitrate-Video-${inNetwork}`, 'false');
      localStorage.setItem(`maxbitrate-Video-${inNetwork}`, String(bitrate));
    } else {
      localStorage.removeItem(`enableautobitratebitrate-Video-${inNetwork}`);
      localStorage.removeItem(`maxbitrate-Video-${inNetwork}`);
    }
  }
}, limit);

test('a stream converted by the server on Jellium follows the room', async () => {
  await limitJelliumQuality(1_000_000);
  try {
    await helpers.startPlayback(browserPage, firstId);
    await helpers.waitForSettled(browserPage);
    await helpers.createRoom(browserPage);
    const sentBefore = (await jellium.evaluate(J.readRecorder)).sent.length;
    await J.jelliumJoinRoom(jellium, (await helpers.owpState(browserPage)).roomId);
    await jelliumSettled();
    expect(await jellium.evaluate(() => window.OpenWatchParty.utils.getVideo().currentSrc)).toMatch(/\.m3u8/);
    await expect.poll(async () => Math.abs(await jelliumDrift()), { timeout: 40_000 }).toBeLessThan(0.5);

    await helpers.togglePlayback(browserPage);
    await expect.poll(async () => (await J.jelliumVideoState(jellium)).paused, { timeout: 15_000 }).toBe(true);
    await new Promise(resolve => setTimeout(resolve, 2500));
    await helpers.togglePlayback(browserPage);
    await expect.poll(async () => (await J.jelliumVideoState(jellium)).paused, { timeout: 15_000 }).toBe(false);
    await new Promise(resolve => setTimeout(resolve, 2500));
    const target = await browserPage.evaluate(() => {
      const video = document.querySelector('video');
      video.currentTime += 60;
      return video.currentTime;
    });
    await expect.poll(async () => Math.abs((await J.jelliumVideoState(jellium)).time - target), { timeout: 30_000 })
      .toBeLessThan(1.5);
    await expect.poll(async () => Math.abs(await jelliumDrift()), { timeout: 40_000 }).toBeLessThan(0.5);
    const own = (await jellium.evaluate(J.readRecorder)).sent.slice(sentBefore)
      .filter(entry => entry.type === 'player_event');
    expect(own).toEqual([]);
  } finally {
    await limitJelliumQuality(0);
  }
});

async function queueBothMovies(evaluate) {
  await evaluate(([first, second]) => {
    window.OpenWatchParty.actions.send('queue_add', {
      items: [{ id: first, title: 'First' }, { id: second, title: 'Second' }]
    });
  }, [firstId, secondId]);
}

test('the queue moves to the next item on Jellium as a guest', async () => {
  await helpers.startPlayback(browserPage, firstId);
  await helpers.waitForSettled(browserPage);
  await helpers.createRoom(browserPage);
  await J.jelliumJoinRoom(jellium, (await helpers.owpState(browserPage)).roomId);
  await jelliumSettled();
  await queueBothMovies((fn, arg) => browserPage.evaluate(fn, arg));
  const sentBefore = (await jellium.evaluate(J.readRecorder)).sent.length;

  await browserPage.evaluate(() => {
    const video = document.querySelector('video');
    video.currentTime = video.duration - 14;
  });
  await expect.poll(() => playingItem(browserPage), { timeout: 60_000 }).toBe(secondId);
  await expect.poll(jelliumPlayingItem, { timeout: 60_000 }).toBe(secondId);
  await J.waitForJelliumPlaying(jellium);
  expect((await J.jelliumOwpState(jellium)).inRoom).toBe(true);
  const own = (await jellium.evaluate(J.readRecorder)).sent.slice(sentBefore)
    .filter(entry => entry.type === 'player_event');
  expect(own).toEqual([]);
});

test('the queue moves to the next item with Jellium as the host', async () => {
  await J.jelliumStartPlayback(jellium, firstId);
  await J.jelliumCreateRoom(jellium);
  await helpers.joinRoomFromHeader(browserPage, (await J.jelliumOwpState(jellium)).roomId);
  await helpers.waitForSettled(browserPage);
  await jelliumSettled();
  await queueBothMovies((fn, arg) => jellium.evaluate(fn, arg));

  await jellium.evaluate(() => {
    const video = window.OpenWatchParty.utils.getVideo();
    video.currentTime = video.duration - 14;
  });
  await expect.poll(jelliumPlayingItem, { timeout: 60_000 }).toBe(secondId);
  await expect.poll(() => playingItem(browserPage), { timeout: 60_000 }).toBe(secondId);
  await helpers.waitForPlaying(browserPage);
  expect((await helpers.owpState(browserPage)).inRoom).toBe(true);
});

test('leaving the player on Jellium leaves the room', async () => {
  await helpers.startPlayback(browserPage, firstId);
  await helpers.waitForSettled(browserPage);
  await helpers.createRoom(browserPage);
  await J.jelliumJoinRoom(jellium, (await helpers.owpState(browserPage)).roomId);
  await jelliumSettled();

  // Jellyfin's back button stops the player and closes it.
  await jellium.evaluate(() => history.back());
  await J.waitJelliumInRoom(jellium, false);
  await helpers.expectParticipants(browserPage, 1);
});

// The user's condition: Jellium must work as well as a browser. A browser
// guest and Jellium follow the same browser host; positions are compared at
// the same wall-clock instant (one clock: every process runs on this server).
// Run with OWP_MEASURE=1; prints one MEASURE line with the numbers.
test('measure: Jellium against a browser guest', async ({ browser }) => {
  test.skip(process.env.OWP_MEASURE !== '1', 'set OWP_MEASURE=1 to measure');
  test.setTimeout(240_000);
  const guestContext = await browser.newContext();
  const guestPage = await guestContext.newPage();
  try {
    await helpers.login(guestPage, helpers.THIRD_USER);
    await helpers.startPlayback(browserPage, firstId);
    await helpers.waitForSettled(browserPage);
    await helpers.createRoom(browserPage);
    const { roomId } = await helpers.owpState(browserPage);
    await helpers.joinRoomFromHeader(guestPage, roomId);
    await J.jelliumJoinRoom(jellium, roomId);
    await helpers.waitForSettled(guestPage);
    await jelliumSettled();
    // "With the drift already corrected" (design, section 6): both guests
    // within OWP's 40 ms dead zone at normal speed for 3 s in a row.
    const settled = () => {
      const owp = window.OpenWatchParty;
      const video = owp.utils.getVideo();
      return Boolean(video && !owp.state.isInitialSync && video.playbackRate === 1
        && Math.abs(owp.playback.expectedPosition() - video.currentTime) < 0.04);
    };
    let steadySince = 0;
    await expect.poll(async () => {
      const both = (await guestPage.evaluate(settled)) && (await jellium.evaluate(settled));
      if (!both) steadySince = 0;
      else if (!steadySince) steadySince = Date.now();
      return Boolean(steadySince && Date.now() - steadySince >= 3000);
    }, { timeout: 90_000, intervals: [250] }).toBe(true);
    await guestPage.evaluate(J.installRecorder);
    const read = () => {
      const owp = window.OpenWatchParty;
      const video = owp.utils.getVideo();
      return { at: performance.timeOrigin + performance.now(), time: video.currentTime, paused: video.paused, rate: video.playbackRate };
    };
    const sample = async (evaluate) => evaluate(read);
    const sources = {
      host: fn => browserPage.evaluate(fn),
      browser: fn => guestPage.evaluate(fn),
      jellium: fn => jellium.evaluate(fn)
    };
    const recorded = async () => ({
      browser: await guestPage.evaluate(J.readRecorder),
      jellium: await jellium.evaluate(J.readRecorder)
    });
    const before = await recorded();

    // 60 s of playback, every 0.5 s: each guest against the host, at one instant.
    const offsets = { browser: [], jellium: [] };
    // The drift as each guest's OWP sees it (what its speed correction acts on).
    const owpDrift = { browser: [], jellium: [] };
    const seenDrift = () => {
      const owp = window.OpenWatchParty;
      return owp.playback.expectedPosition() - owp.utils.getVideo().currentTime;
    };
    for (let i = 0; i < 120; i++) {
      owpDrift.browser.push(await sources.browser(seenDrift));
      owpDrift.jellium.push(await sources.jellium(seenDrift));
      const [host, guestB, guestJ] = await Promise.all([sample(sources.host), sample(sources.browser), sample(sources.jellium)]);
      const at = Math.max(host.at, guestB.at, guestJ.at);
      const position = s => s.time + (s.paused ? 0 : (at - s.at) / 1000 * s.rate);
      offsets.browser.push(Math.abs(position(host) - position(guestB)));
      offsets.jellium.push(Math.abs(position(host) - position(guestJ)));
      await new Promise(resolve => setTimeout(resolve, 500));
    }
    const middle = await recorded();

    // Room commands from the host: how long until each guest shows them.
    const until = async (source, check) => {
      const start = Date.now();
      await expect.poll(async () => check(await sample(source)), { timeout: 15_000, intervals: [50] }).toBe(true);
      return Date.now() - start;
    };
    const latencies = { browser: [], jellium: [] };
    const command = async (act, check) => {
      await new Promise(resolve => setTimeout(resolve, 3000));
      const target = await act();
      const [b, j] = await Promise.all([until(sources.browser, s => check(s, target)), until(sources.jellium, s => check(s, target))]);
      latencies.browser.push(b);
      latencies.jellium.push(j);
    };
    for (let round = 0; round < 3; round++) {
      await command(() => helpers.togglePlayback(browserPage), s => s.paused);
      await command(() => helpers.togglePlayback(browserPage), s => !s.paused);
      await command(() => browserPage.evaluate(() => {
        const video = document.querySelector('video');
        video.currentTime += 30;
        return video.currentTime;
      }), (s, target) => Math.abs(s.time - target) < 1);
    }
    const after = await recorded();

    const sorted = values => [...values].sort((a, b) => a - b);
    const percentile = (values, p) => sorted(values)[Math.min(values.length - 1, Math.floor(values.length * p))];
    const own = (record, from) => record.sent.slice(from.sent.length).filter(entry => entry.type === 'player_event');
    const result = {
      offsetMs: Object.fromEntries(Object.entries(offsets).map(([name, values]) =>
        [name, { median: Math.round(percentile(values, 0.5) * 1000), p95: Math.round(percentile(values, 0.95) * 1000) }])),
      latencyMs: latencies,
      owpDriftMs: Object.fromEntries(Object.entries(owpDrift).map(([name, values]) =>
        [name, { median: Math.round(percentile(values, 0.5) * 1000), p05: Math.round(percentile(values, 0.05) * 1000),
          p95: Math.round(percentile(values, 0.95) * 1000) }])),
      jelliumRates: middle.jellium.rates.filter(entry => entry.at > (before.jellium.rates.at(-1)?.at || 0))
        .map(entry => `${entry.rate}@${Math.round((entry.drift || 0) * 1000)}ms`),
      // A correction: the speed leaving 1 (its later steps are the same one).
      correctionsPerMinute: Object.fromEntries(['browser', 'jellium'].map(name => {
        const since = before[name].rates.at(-1)?.at || 0;
        const steps = middle[name].rates.filter(entry => entry.at > since);
        return [name, steps.filter((entry, index) => entry.rate !== 1 && (index === 0 || steps[index - 1].rate === 1)).length];
      })),
      rateChangesPerMinute: {
        browser: middle.browser.rateChanges - before.browser.rateChanges,
        jellium: middle.jellium.rateChanges - before.jellium.rateChanges
      },
      ownPlayerEvents: {
        browser: own(after.browser, before.browser).map(entry => entry.action),
        jellium: own(after.jellium, before.jellium).map(entry => entry.action)
      }
    };
    console.log(`MEASURE ${JSON.stringify(result)}`);

    // The design's criteria (owp-pr/diseno-mpv-20261122.md, section 6).
    expect(result.offsetMs.jellium.median).toBeLessThanOrEqual(result.offsetMs.browser.median + 20);
    expect(result.offsetMs.jellium.p95).toBeLessThanOrEqual(result.offsetMs.browser.p95 + 50);
    latencies.jellium.forEach((value, index) => {
      expect(Math.abs(value - latencies.browser[index])).toBeLessThanOrEqual(100);
    });
    expect(result.ownPlayerEvents.jellium).toEqual([]);
    expect(result.rateChangesPerMinute.jellium).toBeLessThanOrEqual(result.rateChangesPerMinute.browser);
  } finally {
    await helpers.leaveIfInRoom(guestPage);
    await guestContext.close();
  }
});
