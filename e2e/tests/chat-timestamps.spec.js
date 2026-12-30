const { test, expect } = require('@playwright/test');
const helpers = require('./helpers');

const position = async page => (await helpers.videoState(page)).time;
const minute = (page, text) => page.locator('#owp-chat-messages button.owp-chat-timestamp', { hasText: text });

async function expectBothNear(pages, seconds) {
  for (const page of pages) {
    await expect.poll(async () => Math.abs(await position(page) - seconds), { timeout: 20_000 }).toBeLessThan(8);
    await helpers.waitForPlaying(page);
  }
}

test('a minute in the chat moves the room after a confirmation, for those who may seek', async ({ browser }) => {
  const contexts = await Promise.all([0, 1].map(() => browser.newContext()));
  const [host, guest] = await Promise.all(contexts.map(context => context.newPage()));
  try {
    await helpers.login(host, helpers.HOST_USER);
    await helpers.login(guest, helpers.GUEST_USER);
    const movieId = await helpers.findMovieId(host, 'Wing It!');
    await helpers.startPlayback(host, movieId);
    await helpers.waitForSettled(host);
    await helpers.createRoom(host);
    const { roomId } = await helpers.owpState(host);
    await helpers.joinRoomFromHeader(guest, roomId);
    await helpers.expectParticipants(host, 2);
    await helpers.waitForSettled(guest);

    await helpers.clickRoomBar(host, '#owp-btn-chat');
    await helpers.clickRoomBar(guest, '#owp-btn-chat');
    await guest.evaluate(() => window.OpenWatchParty.chat.send('mirá 1:12 y 21:30'));

    // Only a minute inside the movie, and only for who may seek.
    await expect(minute(host, '1:12')).toBeEnabled();
    await expect(minute(host, '21:30')).toBeDisabled();
    await expect(minute(guest, '1:12')).toBeDisabled();
    await expect(minute(guest, '21:30')).toBeDisabled();

    const row = host.locator('#owp-chat-messages .owp-chat-seek');
    const before = await position(host);
    await helpers.clickRoomBar(host, minute(host, '1:12'));
    await expect(row).toHaveCount(1);
    await helpers.clickRoomBar(host, row.getByRole('button', { name: 'Cancel' }));
    await expect(row).toHaveCount(0);
    expect(await position(host)).toBeLessThan(before + 15);

    await helpers.clickRoomBar(host, minute(host, '1:12'));
    await helpers.clickRoomBar(host, row.getByRole('button', { name: 'Go to 1:12 for everyone' }));
    await expect(row).toHaveCount(0);
    await expectBothNear([host, guest], 72);

    // Once guests may seek, the guest's minute takes the room too.
    await helpers.clickRoomBar(host, '#owp-btn-people');
    const toggle = host.locator('#owp-room-permissions [data-permission="seek"]');
    await helpers.clickRoomBar(host, toggle);
    await expect(toggle).toHaveAttribute('aria-checked', 'true');
    await expect.poll(() => guest.evaluate(() => window.OpenWatchParty.state.roomPermissions.seek)).toBe(true);

    await host.evaluate(() => window.OpenWatchParty.chat.send('y en 0:35'));
    await expect(minute(guest, '0:35')).toBeEnabled();
    await guest.waitForFunction(() => !window.OpenWatchParty.state.isSyncing);
    await helpers.clickRoomBar(guest, minute(guest, '0:35'));
    await helpers.clickRoomBar(guest, guest.getByRole('button', { name: 'Go to 0:35 for everyone' }));
    await expectBothNear([guest, host], 35);
  } finally {
    await helpers.leaveIfInRoom(guest);
    await helpers.leaveIfInRoom(host);
    await Promise.all(contexts.map(context => context.close()));
  }
});
