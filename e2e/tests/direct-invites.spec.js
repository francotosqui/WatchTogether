const { test, expect } = require('@playwright/test');
const helpers = require('./helpers');

test.describe.configure({ mode: 'serial' });

// The server takes one invitation a minute for an account, from one room or
// one person: each test that invites uses its own pair.
const { HOST_USER, GUEST_USER, THIRD_USER } = helpers;
const MOVIE = 'Wing It!';
const OTHER_MOVIE = 'Sprite Fright';

const contexts = {};
const pages = {};
let movieId;

test.beforeAll(async ({ browser }) => {
  for (const user of [HOST_USER, GUEST_USER, THIRD_USER]) {
    contexts[user] = await browser.newContext();
    pages[user] = await contexts[user].newPage();
    await helpers.login(pages[user], user);
  }
  movieId = await helpers.findMovieId(pages[HOST_USER], MOVIE);
});

test.afterAll(async () => {
  for (const context of Object.values(contexts)) await context.close();
});

test.beforeEach(async () => {
  for (const page of Object.values(pages)) {
    await helpers.leaveIfInRoom(page);
    await page.goto('/#/home');
    await helpers.waitForClient(page);
  }
});

const card = page => page.locator('#owp-invite-card');
const list = page => page.locator('#owp-invite-section');
const inviteButton = (page, user) => list(page).getByRole('button', { name: `Invite ${user}`, exact: true });

async function openRoom(page, { approval = false } = {}) {
  await helpers.startPlayback(page, movieId);
  await helpers.waitForSettled(page);
  await helpers.openPanelFromOsd(page);
  if (approval) await helpers.clickRoomBar(page, page.getByRole('switch', { name: 'Ask to join', exact: true }));
  await helpers.clickRoomBar(page, '#owp-btn-create');
  await helpers.waitInRoom(page, true);
}

async function openShare(page) {
  await helpers.clickRoomBar(page, '#owp-btn-invite');
  await expect(list(page)).toBeVisible();
}

// The list is asked for only while it is in sight.
async function expectListed(page, user, listed) {
  await expect(async () => {
    await helpers.ensureRoomBarVisible(page);
    await expect(inviteButton(page, user)).toHaveCount(listed ? 1 : 0, { timeout: 2_000 });
  }).toPass({ timeout: 20_000 });
}

async function invite(page, user) {
  await helpers.clickRoomBar(page, inviteButton(page, user));
}

test('accepting enters a room that asks for approval, with no request', async () => {
  const [host, guest] = [pages[HOST_USER], pages[GUEST_USER]];
  await openRoom(host, { approval: true });
  await openShare(host);
  await invite(host, GUEST_USER);

  await expect(card(guest)).toContainText(`${HOST_USER} invites you to watch`);
  await expect(card(guest)).toContainText(MOVIE);
  await card(guest).getByRole('button', { name: 'Join', exact: true }).click();

  await helpers.waitInRoom(guest, true);
  await helpers.expectParticipants(host, 2);
  await expect(card(guest)).toHaveCount(0);
  await expect(host.locator('#owp-request-card')).toHaveCount(0);
  await helpers.ensureRoomBarVisible(host);
  await expect(inviteButton(host, GUEST_USER)).toHaveCount(0);
});

test('Not now is told to the host, who cannot invite again yet', async () => {
  const [host, third] = [pages[HOST_USER], pages[THIRD_USER]];
  await openRoom(host);
  await openShare(host);
  await invite(host, THIRD_USER);
  await card(third).getByRole('button', { name: 'Not now', exact: true }).click();

  await expect(card(third)).toHaveCount(0);
  await expect(list(host)).toContainText('Said not now');
  await expect(inviteButton(host, THIRD_USER)).toHaveAttribute('aria-disabled', 'true');
  expect((await helpers.owpState(third)).inRoom).toBe(false);
});

test('Do not disturb takes a person off the list', async () => {
  const [host, third] = [pages[HOST_USER], pages[THIRD_USER]];
  await openRoom(host);
  await openShare(host);
  await expect(inviteButton(host, THIRD_USER)).toBeVisible();

  await helpers.openPanelFromHeader(third);
  const dnd = third.getByRole('switch', { name: 'Do not disturb', exact: true });
  await dnd.click();
  await expect(dnd).toHaveAttribute('aria-checked', 'true');
  await expectListed(host, THIRD_USER, false);

  await dnd.click();
  await expect(dnd).toHaveAttribute('aria-checked', 'false');
  await expectListed(host, THIRD_USER, true);
});

test('Copy still copies the invite link', async () => {
  const host = pages[HOST_USER];
  await contexts[HOST_USER].grantPermissions(['clipboard-read', 'clipboard-write']);
  await openRoom(host);
  await openShare(host);
  await helpers.clickRoomBar(host, list(host).getByRole('button', { name: 'Copy', exact: true }));
  await expect(host.locator('.owp-toast-system')).toContainText('Invite link copied');
  expect(await host.evaluate(() => navigator.clipboard.readText())).toContain('owp_invite');
});

test('accepting in one tab closes the card in the other', async () => {
  const [owner, third] = [pages[GUEST_USER], pages[THIRD_USER]];
  const otherTab = await contexts[THIRD_USER].newPage();
  try {
    await otherTab.goto('/#/home');
    await helpers.waitForClient(otherTab);
    await openRoom(owner);
    await openShare(owner);
    await invite(owner, THIRD_USER);
    await expect(card(third)).toBeVisible();
    await expect(card(otherTab)).toBeVisible();

    await third.bringToFront();
    await card(third).getByRole('button', { name: 'Join', exact: true }).click();
    await helpers.waitInRoom(third, true);
    await expect(card(otherTab)).toHaveCount(0);
    expect((await helpers.owpState(otherTab)).inRoom).toBe(false);
  } finally {
    await otherTab.close();
  }
});

test('the card shows over the player, and joining moves to the room item', async () => {
  const [owner, viewer] = [pages[THIRD_USER], pages[HOST_USER]];
  await helpers.startPlayback(viewer, await helpers.findMovieId(viewer, OTHER_MOVIE));
  await openRoom(owner);
  await openShare(owner);
  await invite(owner, HOST_USER);

  await viewer.bringToFront();
  await expect(card(viewer)).toBeVisible();
  await expect(card(viewer)).toContainText(MOVIE);
  await card(viewer).getByRole('button', { name: 'Join', exact: true }).click();

  await helpers.waitInRoom(viewer, true);
  await expect
    .poll(() => viewer.evaluate(() => window.OpenWatchParty.utils.getPlayingItemId()), { timeout: 30_000 })
    .toBe(movieId);
  await helpers.waitForPlaying(viewer);
});
