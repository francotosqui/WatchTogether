(() => {
  const OWP = window.OpenWatchParty = window.OpenWatchParty || {};
  const ui = OWP.ui = OWP.ui || {};
  const views = ui._panelViews = ui._panelViews || {};
  const state = OWP.state;
  const t = OWP.i18n.t;
  const { PANEL_ID, PANEL_CONTROLS_HIDDEN_CLASS } = OWP.constants;
  const { createElement } = views;

  // Direct invitations on screen: the Share drop-down, the invitation card and
  // the lobby's "Do not disturb" (see app/direct-invites.js).
  const SECTION_ID = 'owp-invite-section';
  const COPY_ID = 'owp-invite-copy';
  const CARD_ID = 'owp-invite-card';
  const ACCEPT_ID = 'owp-invite-accept';
  const DECLINE_ID = 'owp-invite-decline';
  const DND_ID = 'owp-dnd';
  const CARD_GAP_PX = 8;

  const pillButton = (className, label, onClick, disabled = false) => {
    const button = createElement('button', `owp-pill-btn ${className}`, label);
    button.type = 'button';
    if (disabled) button.setAttribute('aria-disabled', 'true');
    button.onclick = () => {
      if (button.getAttribute('aria-disabled') !== 'true') onClick();
    };
    return button;
  };

  const textColumn = (label, hint) => {
    const text = createElement('div', 'owp-perm-text');
    text.append(createElement('span', 'owp-perm-label', label), createElement('span', 'owp-perm-hint', hint));
    return text;
  };

  const userRow = (user) => {
    const name = user.name || t('anonymous');
    const row = createElement('div', 'owp-participant');
    const main = createElement('span', 'owp-participant-main');
    main.appendChild(createElement('span', 'owp-participant-name', name));
    if (user.status) {
      const invited = user.status === 'invited';
      main.appendChild(createElement('span', `owp-participant-status ${invited ? 'info' : 'idle'}`,
        t(invited ? 'inviteSent' : 'inviteDeclined')));
    }
    const button = pillButton(user.can_invite ? 'primary' : 'secondary', t('inviteUser'),
      () => OWP.directInvites.invite(user.user_id), !user.can_invite);
    button.dataset.userId = user.user_id;
    button.setAttribute('aria-label', t('inviteUserName', { name }));
    row.append(OWP.avatars.create(name, user.user_id), main, button);
    return row;
  };

  // The link is the host's; the room Administrator only sees who can be invited.
  const fillInviteSection = (section) => {
    const parts = [];
    if (state.isHost) {
      const link = createElement('div', 'owp-perm-row');
      const copy = pillButton('secondary', t('inviteCopy'), () => OWP.actions?.copyInviteLink?.());
      copy.id = COPY_ID;
      link.append(textColumn(t('inviteLinkTitle'), t('inviteLinkHint')), copy);
      parts.push(link);
    }
    const online = createElement('div', 'owp-perm');
    online.appendChild(createElement('div', 'owp-perm-title', t('inviteOnline')));
    if (state.invitable?.length === 0) {
      online.appendChild(createElement('div', 'owp-perm-hint', t(state.isHost ? 'inviteNobody' : 'inviteNobodyShort')));
    }
    (state.invitable || []).forEach(user => online.appendChild(userRow(user)));
    parts.push(online);
    section.replaceChildren(...parts);
  };

  // Drawn again only when something changed; a focused button keeps the focus.
  const updateSection = (section) => {
    const key = JSON.stringify([state.isHost, state.invitable]);
    if (section.dataset.key === key) return;
    const active = document.activeElement;
    const inside = Boolean(active) && section.contains(active);
    const focusedId = inside ? active.id : '';
    const focusedUser = inside ? active.dataset?.userId : '';
    section.dataset.key = key;
    fillInviteSection(section);
    if (!inside) return;
    const same = focusedId
      ? document.getElementById(focusedId)
      : Array.from(section.querySelectorAll('button')).find(button => button.dataset.userId === focusedUser);
    (same || document.getElementById('owp-btn-invite'))?.focus?.({ preventScroll: true });
  };

  const createInviteSection = () => {
    const section = createElement('div');
    section.id = SECTION_ID;
    updateSection(section);
    return section;
  };

  const updateInviteSection = () => {
    const section = document.getElementById(SECTION_ID);
    if (section) updateSection(section);
  };

  const createCard = (entry) => {
    const card = createElement('div', 'owp-queue-next owp-queue-float owp-invite-card');
    card.id = CARD_ID;
    card.setAttribute('role', 'group');
    // Without a title the member can see, the card names the room instead.
    const from = entry.from || t('anonymous');
    const heading = t(entry.title === null ? 'inviteFromRoom' : 'inviteFrom', { name: from });
    const title = entry.title === null ? OWP.i18n.localizeRoomName(entry.roomName) : entry.title || t('loading');
    card.setAttribute('aria-label', heading);
    const text = createElement('span', 'owp-queue-next-text');
    text.append(createElement('span', 'owp-queue-sub', heading), createElement('b', '', title));
    const actions = createElement('div', 'owp-queue-next-actions');
    const accepting = state.acceptingInviteId === entry.id;
    const decline = pillButton('secondary', t('inviteDecline'), () => OWP.directInvites.decline(entry.id), accepting);
    decline.id = DECLINE_ID;
    const accept = pillButton('primary', t('inviteAccept'), () => OWP.directInvites.accept(entry.id), accepting);
    accept.id = ACCEPT_ID;
    actions.append(decline, accept);
    card.append(OWP.avatars.create(from, entry.fromUserId), text, actions);
    // Over the player, presses and keys on the card are not the player's.
    for (const type of ['pointerdown', 'mousedown', 'click', 'dblclick', 'keydown', 'keyup', 'keypress']) {
      card.addEventListener(type, event => event.stopPropagation?.());
    }
    if (entry.title !== undefined && !entry.announced) {
      entry.announced = true;
      views.announce?.(`${heading}: ${title}`);
    }
    return card;
  };

  // What is already at the top right: the card goes below it.
  const obstacles = () => {
    const panel = document.getElementById(PANEL_ID);
    const shown = panel && !panel.classList.contains('hide') && !panel.classList.contains(PANEL_CONTROLS_HIDDEN_CLASS);
    return [
      shown ? panel : null,
      ...['owp-away', 'owp-queue-next', 'owp-queue-end']
        .map(id => document.getElementById(id))
        .filter(strip => strip?.classList.contains('owp-queue-float')),
      document.getElementById('owp-start-float')
    ].filter(Boolean);
  };

  const placeCard = (card) => {
    if (typeof card.getBoundingClientRect !== 'function') return;
    card.style.top = '';
    const own = card.getBoundingClientRect();
    let top = own.top;
    obstacles().forEach((element) => {
      const rect = element.getBoundingClientRect();
      if (rect.height && rect.left < own.right && rect.right > own.left) top = Math.max(top, rect.bottom + CARD_GAP_PX);
    });
    if (top === own.top) return;
    const lowest = window.innerHeight - own.height - CARD_GAP_PX;
    card.style.top = `${Math.round(Math.max(own.top, Math.min(top, lowest)))}px`;
  };

  // Also from the sync tick, to follow what is around it: the card is only
  // drawn again when it changes. It never takes the focus by itself.
  const updateInviteCard = () => {
    const entry = state.invitations[0];
    let card = document.getElementById(CARD_ID);
    if (!entry) {
      card?.remove();
      return;
    }
    const key = JSON.stringify([entry.id, entry.title === undefined, entry.title, state.acceptingInviteId === entry.id]);
    if (!card || card.dataset.key !== key) {
      const focused = card?.contains(document.activeElement) ? document.activeElement.id : '';
      card?.remove();
      card = createCard(entry);
      card.dataset.key = key;
      document.body.appendChild(card);
      if (focused) document.getElementById(focused)?.focus?.({ preventScroll: true });
    }
    placeCard(card);
  };

  const createDoNotDisturb = () => {
    const section = createElement('div', 'owp-perm');
    section.id = DND_ID;
    const row = createElement('div', 'owp-perm-row');
    const button = createElement('button', 'owp-perm-switch');
    button.id = 'owp-dnd-switch';
    button.type = 'button';
    button.setAttribute('role', 'switch');
    button.setAttribute('aria-label', t('dndTitle'));
    button.onclick = () => OWP.directInvites.setDoNotDisturb(!OWP.directInvites.doNotDisturb());
    row.append(textColumn(t('dndTitle'), t('dndHint')), button);
    section.appendChild(row);
    return section;
  };

  // In the lobby, above its footer, with a server that has direct invitations.
  const updateDoNotDisturb = () => {
    let section = document.getElementById(DND_ID);
    const footer = document.getElementById(PANEL_ID)?.querySelector('.owp-footer');
    if (state.inRoom || !footer || !OWP.directInvites?.supported()) {
      section?.remove();
      return;
    }
    if (!section) {
      section = createDoNotDisturb();
      footer.parentNode.insertBefore(section, footer);
    }
    section.querySelector('.owp-perm-switch').setAttribute('aria-checked', String(OWP.directInvites.doNotDisturb()));
  };

  Object.assign(ui, { createInviteSection, updateInviteSection, updateInviteCard, updateDoNotDisturb });
})();
