const { test, expect } = require('@playwright/test');
const helpers = require('./helpers');

// Needs a lab session server started with MAX_PARTICIPANTS_PER_ROOM=2 and
// MAX_ROOMS_PER_USER=1.
test.skip(process.env.OWP_ROOM_LIMITS !== '1', 'needs a session server with room limits');

let contexts;
let pages;

async function open(browser, username) {
  const context = await browser.newContext();
  contexts.push(context);
  const page = await context.newPage();
  pages.push(page);
  await helpers.login(page, username);
  return page;
}

async function createRoom(page) {
  await helpers.startPlayback(page, await helpers.findMovieId(page, 'Wing It!'));
  await page.evaluate(() => window.OpenWatchParty.actions.createRoom());
}

async function expectToast(page, key) {
  const text = await page.evaluate(name => window.OpenWatchParty.i18n.t(name), key);
  await expect(page.getByText(text)).toBeVisible();
}

test.beforeEach(() => {
  contexts = [];
  pages = [];
});

test.afterEach(async () => {
  for (const page of pages) {
    await page.evaluate(() => window.OpenWatchParty?.actions?.leaveRoom?.()).catch(() => {});
  }
  for (const context of contexts) await context.close();
});

test('the third person is told the room is full', async ({ browser }) => {
  const host = await open(browser, helpers.HOST_USER);
  const guest = await open(browser, helpers.GUEST_USER);
  const third = await open(browser, helpers.THIRD_USER);
  await createRoom(host);
  await helpers.waitInRoom(host);
  const { roomId } = await helpers.owpState(host);

  await guest.evaluate(id => window.OpenWatchParty.actions.joinRoom(id), roomId);
  await helpers.waitInRoom(guest);
  await third.evaluate(id => window.OpenWatchParty.actions.joinRoom(id), roomId);

  await expectToast(third, 'errorRoomFull');
  await helpers.waitInRoom(third, false);
});

test('an account at its room limit cannot open a second one', async ({ browser }) => {
  const first = await open(browser, helpers.HOST_USER);
  await createRoom(first);
  await helpers.waitInRoom(first);
  const { roomId } = await helpers.owpState(first);

  const second = await open(browser, helpers.HOST_USER);
  await createRoom(second);

  await expectToast(second, 'errorUserRoomLimit');
  await helpers.waitInRoom(second, false);
  const state = await helpers.owpState(first);
  expect(state.inRoom).toBe(true);
  expect(state.roomId).toBe(roomId);
});
