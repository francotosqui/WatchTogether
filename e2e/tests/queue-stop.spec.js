const { test, expect } = require('@playwright/test');
const helpers = require('./helpers');

test.describe.configure({ mode: 'serial' });

const FIRST = 'Wing It!';
const SECOND = 'Sprite Fright';

let hostContext;
let guestContext;
let host;
let guest;
let firstId;
let secondId;

test.beforeAll(async ({ browser }) => {
  hostContext = await browser.newContext();
  guestContext = await browser.newContext();
  host = await hostContext.newPage();
  guest = await guestContext.newPage();
  await helpers.login(host, helpers.HOST_USER);
  await helpers.login(guest, helpers.GUEST_USER);
  firstId = await helpers.findMovieId(host, FIRST);
  secondId = await helpers.findMovieId(host, SECOND);
});

test.afterAll(async () => {
  await hostContext?.close();
  await guestContext?.close();
});

test.beforeEach(async () => {
  await helpers.leaveIfInRoom(host);
  await helpers.leaveIfInRoom(guest);
});

const queueOf = page => page.evaluate(() => window.OpenWatchParty.state.queueItems.map(item => item.id));
const playingItem = page => page.evaluate(() => window.OpenWatchParty.utils.getPlayingItemId());
const stopOf = page => page.evaluate(() => window.OpenWatchParty.state.queueStop);
const seekNearEnd = page => page.evaluate(() => {
  const video = document.querySelector('video');
  video.currentTime = video.duration - 6;
});

async function openQueuedRoom() {
  await helpers.startPlayback(host, firstId);
  await helpers.waitForSettled(host);
  await helpers.createRoom(host);
  const room = await helpers.owpState(host);
  await helpers.joinRoomFromHeader(guest, room.roomId);
  await helpers.expectParticipants(guest, 2);
  await helpers.waitForSettled(guest);

  await host.evaluate(([first, second]) => {
    window.OpenWatchParty.actions.send('queue_add', {
      items: [{ id: first, title: 'First' }, { id: second, title: 'Second' }]
    });
  }, [firstId, secondId]);
  await expect.poll(() => queueOf(guest), { timeout: 10_000 }).toEqual([firstId, secondId]);
}

async function finishAfterThisOne() {
  await helpers.clickRoomBar(host, '#owp-btn-queue');
  await helpers.clickRoomBar(host, '#owp-queue-stop');
  await expect.poll(() => stopOf(guest), { timeout: 10_000 }).toBe(true);
}

// Both stay in the room, paused just before the end of the first item.
async function expectPausedAtTheEnd() {
  for (const page of [host, guest]) {
    await helpers.waitForPaused(page);
    await expect(page.locator('#owp-queue-end')).toContainText("That's it for today");
  }
  // Well past where the video would have ended.
  await guest.waitForTimeout(6_000);
  for (const page of [host, guest]) {
    const video = await helpers.videoState(page);
    expect(video.paused).toBe(true);
    expect(await playingItem(page)).toBe(firstId);
    expect((await helpers.owpState(page)).inRoom).toBe(true);
    expect(await page.evaluate(() => window.OpenWatchParty.state.queueCountdownUntil)).toBe(0);
    await expect(page.locator('#owp-queue-next')).toHaveCount(0);
  }
}

test('the room stops after its item, and the host plays one more', async () => {
  await openQueuedRoom();
  await finishAfterThisOne();
  await helpers.clickRoomBar(guest, '#owp-btn-queue');
  await expect(guest.locator('#owp-queue-section .owp-perm-value')).toHaveText('Yes');
  await expect(guest.locator('#owp-queue-section .owp-queue-now')).toHaveText('Last one');

  await seekNearEnd(host);
  await expectPausedAtTheEnd();
  await expect(host.locator('#owp-queue-end button')).toHaveText('Play one more');
  await expect(guest.locator('#owp-queue-end button')).toHaveCount(0);
  await expect(guest.locator('#owp-queue-end')).toContainText('the host can play one more');

  // Pressing play there neither ends the video nor takes anyone out.
  for (const page of [guest, host, guest, host, guest]) {
    await helpers.togglePlayback(page);
    await page.waitForTimeout(700);
  }
  await expectPausedAtTheEnd();

  await host.locator('#owp-queue-end button').click();
  for (const page of [host, guest]) {
    await expect.poll(() => playingItem(page), { timeout: 60_000 }).toBe(secondId);
    await helpers.waitForPlaying(page);
    await expect.poll(() => stopOf(page)).toBe(false);
    await expect(page.locator('#owp-queue-end')).toHaveCount(0);
  }
});

test('with Jellyfin playing the next episode by itself, the host still stays', async () => {
  await host.evaluate(async () => {
    const userId = window.ApiClient.getCurrentUserId();
    const user = await window.ApiClient.getUser(userId);
    await window.ApiClient.updateUserConfiguration(userId, { ...user.Configuration, EnableNextEpisodeAutoPlay: true });
  });
  // Jellyfin keeps the user it loaded with.
  await host.reload();
  await helpers.waitForClient(host);
  await openQueuedRoom();
  await finishAfterThisOne();

  await seekNearEnd(host);
  await expectPausedAtTheEnd();
});
