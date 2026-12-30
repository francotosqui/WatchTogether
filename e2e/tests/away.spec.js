const { test, expect } = require('@playwright/test');
const helpers = require('./helpers');

test.describe.configure({ mode: 'serial' });

const MOVIE = 'Wing It!';

let hostContext;
let guestContext;
let host;
let guest;
let movieId;

test.beforeAll(async ({ browser }) => {
  hostContext = await browser.newContext();
  guestContext = await browser.newContext();
  host = await hostContext.newPage();
  guest = await guestContext.newPage();
  await helpers.login(host, helpers.HOST_USER);
  await helpers.login(guest, helpers.GUEST_USER);
  movieId = await helpers.findMovieId(host, MOVIE);
});

test.afterAll(async () => {
  await hostContext?.close();
  await guestContext?.close();
});

test.beforeEach(async () => {
  await helpers.leaveIfInRoom(host);
  await helpers.leaveIfInRoom(guest);
});

async function openRoom() {
  await helpers.startPlayback(host, movieId);
  await helpers.waitForSettled(host);
  await helpers.createRoom(host);
  const room = await helpers.owpState(host);
  await helpers.joinRoomFromHeader(guest, room.roomId);
  await helpers.expectParticipants(guest, 2);
  await helpers.waitForSettled(guest);
}

const strip = page => page.locator('#owp-away');

// The server ignores a second change from the same person within a second.
const nextChange = page => page.waitForTimeout(1_200);

async function goAway(page) {
  await helpers.clickRoomBar(page, '#owp-btn-away');
  await expect(strip(page)).toContainText("They're waiting for you");
}

async function comeBack(page) {
  await nextChange(page);
  // The strip's button works with the panel open or closed.
  await page.locator('#owp-away-back').click();
}

async function expectPaused(...pages) {
  for (const page of pages) await helpers.waitForPaused(page);
}

async function expectPlaying(...pages) {
  for (const page of pages) await helpers.waitForPlaying(page);
}

// Long enough for a wrong countdown or a late state update to have played it.
async function expectStillPaused(...pages) {
  await pages[0].waitForTimeout(5_000);
  for (const page of pages) expect((await helpers.videoState(page)).paused).toBe(true);
}

test('the guest leaves: the room waits, and starts again when they return', async () => {
  await openRoom();
  await goAway(guest);
  await expectPaused(host, guest);
  await expect(strip(host)).toContainText('testclient1 will be right back');

  // It stays with the panel closed and the player's controls hidden.
  for (const page of [host, guest]) await page.evaluate(() => window.OpenWatchParty.ui.hidePanel());
  await host.waitForTimeout(6_000);
  for (const page of [host, guest]) await expect(strip(page)).toBeVisible();
  await expectPaused(host, guest);

  await comeBack(guest);
  await expectPlaying(host, guest);
  for (const page of [host, guest]) await expect(strip(page)).toHaveCount(0);
});

test('the host leaves and the guest plays: the room goes on', async () => {
  await openRoom();
  await goAway(host);
  await expectPaused(host, guest);
  await helpers.waitForSettled(guest);
  await nextChange(guest);
  await helpers.togglePlayback(guest);
  await expectPlaying(host, guest);
  for (const page of [host, guest]) await expect(strip(page)).toHaveCount(0);
});

test('leaving a paused room and returning keeps it paused', async () => {
  await openRoom();
  await helpers.togglePlayback(host);
  await expectPaused(host, guest);
  await goAway(guest);
  await comeBack(guest);
  for (const page of [host, guest]) await expect(strip(page)).toHaveCount(0);
  await expectStillPaused(host, guest);
});

test('both leave: the room waits for the last one', async () => {
  await openRoom();
  await goAway(guest);
  await expectPaused(host, guest);
  await goAway(host);

  await comeBack(guest);
  await expect(strip(guest)).toContainText('testhost will be right back');
  await expectStillPaused(host, guest);

  await comeBack(host);
  await expectPlaying(host, guest);
  for (const page of [host, guest]) await expect(strip(page)).toHaveCount(0);
});

test('whoever is away closes the page: the room stops waiting and stays paused', async () => {
  await openRoom();
  await goAway(guest);
  await expectPaused(host, guest);
  await expect(strip(host)).toContainText('testclient1 will be right back');

  await guest.close();
  await expect(strip(host)).toHaveCount(0, { timeout: 20_000 });
  await expectStillPaused(host);
});
