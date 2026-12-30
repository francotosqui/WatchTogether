(() => {
  const OWP = window.OpenWatchParty = window.OpenWatchParty || {};
  const ui = OWP.ui = OWP.ui || {};
  const views = ui._panelViews = ui._panelViews || {};
  const state = OWP.state;
  const t = OWP.i18n.t;
  const { createElement, createIcon } = views;

  // "Be right back": anyone pauses the room until they return. The bar has the
  // button, and a strip says who the room waits for until the server says
  // nobody is away: it can't be closed and has no timer.
  const BUTTON_ID = 'owp-btn-away';
  const STRIP_ID = 'owp-away';
  const BACK_ID = 'owp-away-back';

  const isMe = member => member.client === state.clientId;
  const setAway = away => OWP.actions?.send?.('set_away', { away });

  const updateButton = (away) => {
    let button = document.getElementById(BUTTON_ID);
    const chat = document.getElementById('owp-btn-chat');
    if (!state.inRoom || !state.serverFeatures.includes('away') || !chat) {
      button?.remove();
      return;
    }
    if (!button) {
      button = createElement('button', 'owp-bar-btn');
      button.id = BUTTON_ID;
      button.type = 'button';
      button.appendChild(createIcon('coffee'));
      chat.parentNode.insertBefore(button, chat.nextSibling);
    }
    const label = t(away ? 'awayBack' : 'awayButton');
    button.title = label;
    button.setAttribute('aria-label', label);
    button.setAttribute('aria-pressed', String(away));
    // The state changes when the server answers.
    button.onclick = () => setAway(!away);
  };

  const title = (names) => {
    if (names.length === 1) return t('awayOne', { name: names[0] });
    if (names.length === 2) return t('awayTwo', { first: names[0], second: names[1] });
    return t('awayMany', { count: names.length });
  };

  const createStrip = (mine, names) => {
    const strip = createElement('div', 'owp-queue-next owp-away');
    strip.id = STRIP_ID;
    strip.setAttribute('role', 'status');
    const text = createElement('span', 'owp-queue-next-text');
    text.append(
      createElement('b', '', mine ? t('awayYouTitle') : title(names)),
      createElement('span', 'owp-queue-sub', t(mine ? 'awayYouText' : 'awayText'))
    );
    strip.append(createIcon('coffee'), text);
    if (mine) {
      const actions = createElement('div', 'owp-queue-next-actions');
      const back = createElement('button', 'owp-pill-btn primary', t('awayBack'));
      back.id = BACK_ID;
      back.type = 'button';
      back.onclick = () => setAway(false);
      actions.appendChild(back);
      strip.appendChild(actions);
    }
    return strip;
  };

  // Also from the sync tick, to follow the panel: the DOM is only touched when
  // the strip comes, goes, changes or moves.
  const updateAway = () => {
    const members = state.inRoom && state.serverFeatures.includes('away') ? state.away : [];
    const mine = members.some(isMe);
    updateButton(mine);
    let strip = document.getElementById(STRIP_ID);
    if (!members.length) {
      if (strip) {
        strip.remove();
        ui.applyPlayerControls?.();
      }
      return;
    }
    // Someone who is away is told that, whoever else is away too.
    const names = mine ? [] : members.map(member => member.name || t('anonymous'));
    const key = JSON.stringify([mine, names]);
    let changed = false;
    if (!strip || strip.dataset.key !== key) {
      const focused = document.activeElement?.id === BACK_ID;
      strip?.remove();
      strip = createStrip(mine, names);
      strip.dataset.key = key;
      views.mountStrip(strip);
      if (focused) document.getElementById(BACK_ID)?.focus?.();
      changed = true;
    } else {
      changed = views.mountStrip(strip);
    }
    if (changed) ui.applyPlayerControls?.();
  };

  Object.assign(ui, { updateAway });
})();
