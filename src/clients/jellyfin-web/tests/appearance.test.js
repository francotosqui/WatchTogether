const { describe, it, afterEach } = require('node:test');
const assert = require('node:assert/strict');
const { FakeDocument } = require('./fake-dom.js');

const OWP = require('./setup.js');
const document = new FakeDocument();
globalThis.document = document;
globalThis.ApiClient = {
  accessToken: () => 'jellyfin-token',
  serverAddress: () => 'https://media.example'
};
globalThis.localStorage = { getItem: () => null };
globalThis.sessionStorage = { getItem: () => null };
require('../ui/styles.js');
require('../ws/auth.js');

const { APPEARANCE_STYLE_ID, STYLE_ID } = OWP.constants;

const appearanceStyles = () => document.head.querySelectorAll('style')
  .filter(style => style.id === APPEARANCE_STYLE_ID);
const variables = () => {
  const styles = appearanceStyles();
  assert.equal(styles.length, 1);
  const text = styles[0].textContent;
  return {
    scale: Number(text.match(/--owp-scale: ([\d.]+)/)[1]),
    alpha: Number(text.match(/--owp-surface-alpha: ([\d.]+)/)[1])
  };
};
const set = (opacity, textSize, preset) => {
  OWP.state.appearanceOpacity = opacity;
  OWP.state.appearanceTextSize = textSize;
  OWP.state.appearancePreset = preset;
  OWP.ui.applyAppearance();
};
// The variables a preset sets on top of the scale and the opacity.
const presetVariables = () => Object.fromEntries([...appearanceStyles()[0].textContent
  .matchAll(/(--owp-[a-z0-9-]+): ([^;]+);/g)]
  .filter(([, name]) => name !== '--owp-scale' && name !== '--owp-surface-alpha')
  .map(([, name, value]) => [name, value]));

const respondWith = (body) => {
  globalThis.fetch = async () => ({ ok: true, status: 200, json: async () => body });
};
const responses = {
  authenticated: (settings = {}) => ({
    token: 'session-jwt',
    auth_enabled: true,
    expires_in: 3600,
    user_id: 'user-id',
    user_name: 'User',
    session_server_url: 'wss://media.example/ws',
    ...settings
  }),
  insecure: (settings = {}) => ({
    token: null,
    auth_enabled: false,
    insecure_mode: true,
    user_id: 'user-id',
    user_name: 'User',
    session_server_url: 'wss://media.example/ws',
    ...settings
  })
};

describe('appearance settings', () => {
  afterEach(() => {
    OWP.timers.clearAll();
    OWP.state.tokenRefreshTimer = null;
    appearanceStyles().forEach(style => style.remove());
  });

  it('turns the settings into the text scale and the surface opacity', () => {
    set(80, 18);
    assert.deepEqual(variables(), { scale: 1.5, alpha: 0.8 });
    set(55, 14);
    assert.deepEqual(variables(), { scale: 14 / 12, alpha: 0.55 });
    // One style element, updated in place.
    set(40, 12);
    assert.deepEqual(variables(), { scale: 1, alpha: 0.4 });
  });

  it('falls back to the defaults for a missing or out-of-range value', () => {
    for (const [opacity, textSize] of [[undefined, undefined], [35, 11], [105, 19], [57, 14.5], ['60', '15']]) {
      set(opacity, textSize);
      assert.deepEqual(variables(), { scale: 14 / 12, alpha: 0.55 }, `${opacity} ${textSize}`);
    }
    set(100, 15);
    assert.deepEqual(variables(), { scale: 15 / 12, alpha: 1 });
  });

  it('sets the colors of the preset, and none for Glass, a missing or an unknown one', () => {
    set(55, 14, 'light');
    assert.equal(presetVariables()['--owp-surface'], '248, 247, 243');
    assert.equal(presetVariables()['--owp-ink'], '0, 0, 0');
    set(100, 14, 'contrast');
    assert.equal(presetVariables()['--owp-surface'], '0, 0, 0');
    assert.deepEqual(variables(), { scale: 14 / 12, alpha: 1 });
    set(100, 14, 'solid');
    assert.deepEqual(presetVariables(), { '--owp-blur': '0px' });
    set(95, 14, 'jellyfin');
    assert.equal(presetVariables()['--owp-accent'], '#00a4dc');
    assert.equal(presetVariables()['--owp-surface'], '32, 32, 32');
    assert.equal(presetVariables()['--owp-round'], '0.3');
    assert.equal(presetVariables()['--owp-avatar-bg'], '#00a4dc');
    assert.equal(presetVariables()['--owp-blur'], '0px');
    for (const preset of ['glass', undefined, 'neon', 'constructor']) {
      set(55, 14, preset);
      assert.deepEqual(presetVariables(), {}, String(preset));
    }
  });

  for (const [mode, response] of Object.entries(responses)) {
    it(`applies the appearance of the ${mode} token response, and the defaults without one`, async () => {
      respondWith(response({ appearance_opacity: 85, appearance_text_size: 16, appearance_preset: 'light' }));
      assert.equal((await OWP.actions.fetchAuthToken()).mode, mode);
      assert.deepEqual(variables(), { scale: 16 / 12, alpha: 0.85 });
      assert.equal(presetVariables()['--owp-surface'], '248, 247, 243');

      // An older plugin sends no appearance.
      respondWith(response());
      await OWP.actions.fetchAuthToken();
      assert.deepEqual(variables(), { scale: 14 / 12, alpha: 0.55 });
      assert.deepEqual(presetVariables(), {});
    });
  }
});

describe('appearance styles', () => {
  OWP.ui.injectStyles();
  const css = document.getElementById(STYLE_ID).textContent;

  it('lets each preset set only variables the stylesheet defines', () => {
    const defined = new Set(css.match(/--owp-[a-z0-9-]+(?=:)/g));
    for (const preset of OWP.constants.APPEARANCE.presets) {
      set(55, 14, preset);
      for (const name of Object.keys(presetVariables())) assert.ok(defined.has(name), `${preset} ${name}`);
    }
    appearanceStyles().forEach(style => style.remove());
  });
});
