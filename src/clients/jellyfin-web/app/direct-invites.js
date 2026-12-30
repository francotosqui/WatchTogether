(() => {
  const OWP = window.OpenWatchParty = window.OpenWatchParty || {};
  const state = OWP.state;
  const t = OWP.i18n.t;
  const { PANEL_ID, PANEL_CONTROLS_HIDDEN_CLASS } = OWP.constants;

  // Direct invitations: the host or the room Administrator sees who has
  // Jellyfin Web open and invites them; an invitation shows as a card that
  // lets its receiver straight in (see ui/direct-invites.js).
  const LIST_CHECK_MS = 1000;
  const LIST_REFRESH_CHECKS = 5;
  const ERROR_CODES = ['INVITE_EXPIRED', 'USER_NOT_INVITABLE', 'INVITE_TOO_SOON', 'INVALID_INVITE_PAYLOAD'];

  const supported = () => state.serverFeatures.includes('direct_invites');
  const canInvite = () => supported() && state.inRoom && (state.isHost || state.isAdministrator);
  const send = (type, payload, room) => OWP.actions?.send?.(type, payload, room);
  const updateCard = () => OWP.ui?.updateInviteCard?.();

  // "Do not disturb" is kept per Jellyfin user in this browser.
  const storageKey = () => `owp-dnd-${state.userId || ''}`;
  let unstored = false; // The choice while the storage cannot be used
  const doNotDisturb = () => {
    try {
      return window.localStorage.getItem(storageKey()) === 'on';
    } catch {
      return unstored;
    }
  };

  const dismissAll = () => {
    state.invitations = [];
    state.acceptingInviteId = '';
    updateCard();
  };

  // Until the server has this, the connection is not listed nor invited.
  const applyPreference = () => {
    if (!supported()) return;
    const on = doNotDisturb();
    send('set_do_not_disturb', { on });
    if (on) dismissAll();
    OWP.ui?.updateDoNotDisturb?.();
  };

  const setDoNotDisturb = (on) => {
    unstored = on;
    try {
      window.localStorage.setItem(storageKey(), on ? 'on' : 'off');
    } catch {
      // Storage unavailable: the choice lasts as long as the page.
    }
    applyPreference();
  };

  // Another tab of this browser changed it.
  window.addEventListener?.('storage', (event) => {
    if (event.key === storageKey()) applyPreference();
  });

  const stopList = () => {
    if (state.inviteListTimer) OWP.timers.clear(state.inviteListTimer);
    state.inviteListTimer = null;
  };

  const listOnScreen = () => {
    const panel = document.getElementById(PANEL_ID);
    return Boolean(panel) && !panel.classList.contains('hide')
      && !panel.classList.contains(PANEL_CONTROLS_HIDDEN_CLASS) && document.visibilityState !== 'hidden';
  };

  let checksSinceList = 0;
  const requestList = () => {
    checksSinceList = 0;
    if (canInvite()) send('list_invitable', {});
  };

  // Someone joined or left the room: they go from the list, or back to it.
  const onMembersChanged = () => {
    if (state.roomBarSection === 'invite') requestList();
  };

  // Asks for the list when its drop-down opens, and every five seconds while it
  // is in sight; back in sight after longer, at once.
  const watchList = (open) => {
    if (!open || !canInvite()) {
      stopList();
      return;
    }
    if (state.inviteListTimer) return;
    requestList();
    state.inviteListTimer = OWP.timers.setInterval(() => {
      checksSinceList++;
      if (!canInvite() || state.roomBarSection !== 'invite') stopList();
      else if (checksSinceList >= LIST_REFRESH_CHECKS && listOnScreen()) requestList();
    }, LIST_CHECK_MS, 'room');
  };

  const invite = (userId) => send('invite_user', { user_id: userId });

  const remove = (id) => {
    state.invitations = state.invitations.filter(entry => entry.id !== id);
    updateCard();
  };

  // The item's title as this member sees it; null when it cannot be seen.
  const lookUpTitle = (entry) => {
    const api = window.ApiClient;
    const userId = api?.getCurrentUserId?.() || api?._currentUserId;
    if (!userId) {
      entry.title = null;
      return;
    }
    Promise.resolve()
      .then(() => api.getItem(userId, entry.mediaId))
      .then(item => (item?.Name ? OWP.queue.itemTitle(item) : null))
      .catch(() => null)
      .then((title) => {
        entry.title = title;
        updateCard();
      });
  };

  const onRoomInvite = (msg) => {
    if (!supported() || doNotDisturb()) return;
    const payload = msg.payload;
    const entry = {
      id: payload.id,
      roomId: msg.room,
      roomName: payload.room_name,
      from: payload.from,
      fromUserId: payload.from_user_id,
      mediaId: payload.media_id,
      title: payload.media_id ? undefined : null // undefined while it is looked up
    };
    // A new one from the same room takes the old one's place.
    const index = state.invitations.findIndex(other => other.roomId === entry.roomId);
    if (index < 0) state.invitations.push(entry);
    else state.invitations.splice(index, 1, entry);
    OWP.timers.setTimeout(() => {
      if (state.invitations.includes(entry)) remove(entry.id);
    }, payload.expires_in_ms, 'invite');
    if (entry.mediaId) lookUpTitle(entry);
    updateCard();
  };

  const accept = (id) => {
    const entry = state.invitations.find(other => other.id === id);
    if (!entry || state.acceptingInviteId === id) return;
    state.acceptingInviteId = id;
    send('answer_invite', { id, accept: true }, entry.roomId);
    updateCard();
  };

  const decline = (id) => {
    const entry = state.invitations.find(other => other.id === id);
    if (!entry) return;
    send('answer_invite', { id, accept: false }, entry.roomId);
    remove(id);
  };

  const onInviteClosed = (msg) => {
    const { id, join } = msg.payload;
    if (state.acceptingInviteId === id) state.acceptingInviteId = '';
    remove(id);
    if (!join || !supported()) return;
    // A home card still opening its room must not join that one afterwards.
    state.pendingJoinRoomId = '';
    state.autoJoinAttempt++;
    state.cardPollAttempt++;
    OWP.actions.joinRoom(msg.room, false, '', true);
  };

  const onRoomEntered = (roomId) => {
    if (!state.invitations.some(entry => entry.roomId === roomId)) return;
    state.invitations = state.invitations.filter(entry => entry.roomId !== roomId);
    updateCard();
  };

  // Every authentication: the server waits for the preference, and may have
  // stopped offering invitations.
  const onAuthenticated = () => {
    if (supported()) applyPreference();
    else dismissAll();
    OWP.ui?.updateDoNotDisturb?.();
    if (state.inRoom) OWP.ui?.updateRoomRoleControls?.();
  };

  const onError = (msg) => {
    const code = msg.payload?.code;
    if (!ERROR_CODES.includes(code)) return false;
    if (code === 'INVITE_EXPIRED') {
      // Said only to someone who wanted in: declining an expired one needs nothing.
      const id = state.acceptingInviteId;
      if (!id) return true;
      state.acceptingInviteId = '';
      remove(id);
    }
    OWP.ui?.showToast?.(OWP.i18n.localizeServerError(code, msg.payload.message) || t('unknownError'));
    if (state.roomBarSection === 'invite') requestList();
    return true;
  };

  // The connection is gone, and with it what came over it.
  const reset = () => {
    stopList();
    state.invitable = null;
    dismissAll();
  };

  OWP.directInvites = {
    supported, canInvite, doNotDisturb, setDoNotDisturb, watchList, invite, accept, decline,
    onRoomInvite, onInviteClosed, onRoomEntered, onMembersChanged, onAuthenticated, onError, reset
  };
})();
