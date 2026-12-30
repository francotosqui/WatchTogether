const { test, expect } = require('@playwright/test');
const helpers = require('./helpers');

const NAME = 'Noche de pelis con los chicos';
const LONG_MESSAGE = 'A message long enough to be wider than the bar if it did not wrap. '.repeat(4);

const SCREENS = [
  { title: 'a computer', width: 1280, height: 720, textSize: 14, rows: 1 },
  { title: 'a phone', width: 390, height: 780, textSize: 14, rows: 2 },
  { title: 'a narrow phone with the largest text', width: 320, height: 780, textSize: 18, rows: 0 }
];

const measure = page => page.evaluate(() => {
  const shown = document.querySelector('.owp-room-bar .owp-start-label') || document.querySelector('.owp-room-bar .owp-room-name');
  const bar = document.querySelector('.owp-room-bar').getBoundingClientRect();
  const buttons = [...document.querySelectorAll('.owp-room-bar .owp-bar-btn')].map(button => button.getBoundingClientRect());
  return {
    fits: shown.scrollWidth <= shown.clientWidth,
    inside: bar.left >= 0 && bar.right <= window.innerWidth
      && buttons.every(box => box.left >= bar.left && box.right <= bar.right),
    rows: new Set([Math.round(shown.getBoundingClientRect().top / 20), ...buttons.map(box => Math.round(box.top / 20))]).size,
    width: Math.round(bar.width)
  };
});

test('the bar shows the whole room name and the countdown, with every button in it', async ({ browser }) => {
  const context = await browser.newContext({ locale: 'es-AR' });
  const page = await context.newPage();
  try {
    await helpers.login(page, helpers.HOST_USER);
    await helpers.startPlayback(page, await helpers.findMovieId(page, 'Wing It!'));
    await helpers.waitForSettled(page);
    await helpers.createRoom(page);
    for (const { title, width, height, textSize, rows } of SCREENS) {
      await test.step(title, async () => {
        await page.setViewportSize({ width, height });
        await helpers.ensureRoomBarVisible(page);
        await page.evaluate(({ name, size }) => {
          const { state, ui } = window.OpenWatchParty;
          Object.assign(state, { appearanceTextSize: size, startPhase: 'idle', roomBarSection: '' });
          ui.applyAppearance();
          ui.updateStartLabel();
          state.roomName = name;
          ui.render(true);
        }, { name: NAME, size: textSize });
        const named = await measure(page);
        expect(named.inside).toBe(true);
        if (rows) {
          expect(named.fits).toBe(true);
          expect(named.rows).toBe(rows);
        }

        const counting = await page.evaluate(() => {
          const { state, ui, utils } = window.OpenWatchParty;
          Object.assign(state, { startPhase: 'countdown', startTarget: utils.getServerNow() + 2_900 });
          ui.updateStartLabel();
        }).then(() => measure(page));
        expect(counting).toMatchObject({ fits: true, inside: true });
        if (rows) expect(counting.width).toBe(named.width);

        // What is under the bar takes its width and never widens it.
        await page.evaluate((text) => {
          const { state, ui, chat } = window.OpenWatchParty;
          state.startPhase = 'idle';
          ui.updateStartLabel();
          state.roomBarSection = 'chat';
          ui.render(true);
          chat.system(text);
        }, LONG_MESSAGE);
        expect((await measure(page)).width).toBe(named.width);
      });
    }
  } finally {
    await helpers.leaveIfInRoom(page).catch(() => {});
    await context.close();
  }
});
