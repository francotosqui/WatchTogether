(() => {
  const OWP = window.OpenWatchParty = window.OpenWatchParty || {};
  const h = OWP._wsHandlers = OWP._wsHandlers || {};
  const state = OWP.state;
  const ui = OWP.ui;
  const t = OWP.i18n.t;

  h.handleRoomAccess = (msg) => {
    if (!state.serverFeatures.includes('room_access') || !state.inRoom || msg.room !== state.roomId) return;
    state.roomAccess = { ...msg.payload };
    ui.updateAccessUI?.();
  };
  h.handleJoinRequests = (msg) => {
    if (!state.serverFeatures.includes('room_access') || !state.inRoom || msg.room !== state.roomId) return;
    state.joinRequests = msg.payload.requests;
    ui.updateParticipantList();
    ui.updateAccessUI?.();
  };
  h.handleJoinPending = (msg) => {
    if (!state.serverFeatures.includes('room_access') || state.joinTarget !== msg.room) return;
    if (state.rejoinPending && state.desiredRoomId === msg.room) {
      OWP.actions.completeRoomRejoin(msg.room);
    }
    const roomName = state.pendingJoin?.roomName || state.rooms.find(room => room.id === msg.room)?.name || t('roomName', { name: msg.payload.host_name });
    state.pendingJoin = { roomId: msg.room, roomName, hostName: msg.payload.host_name };
    state.joinOutcome = null;
    ui.updateRoomListUI();
  };
  h.handleJoinRejected = (msg) => {
    if (!state.serverFeatures.includes('room_access') || state.joinTarget !== msg.room) return;
    const roomName = state.pendingJoin?.roomName || state.rooms.find(room => room.id === msg.room)?.name || t('roomName', { name: msg.payload.host_name });
    state.joinTarget = '';
    state.pendingJoin = null;
    state.joinOutcome = { roomId: msg.room, roomName, reason: msg.payload.reason, hostName: msg.payload.host_name };
    if (!state.inRoom) state.roomId = '';
    state.desiredRoomId = '';
    ui.updateRoomListUI();
  };

  h.handleInvitable = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId || !state.serverFeatures.includes('direct_invites')) return;
    state.invitable = msg.payload.users;
    ui.updateInviteSection?.();
  };
  h.handleRoomInvite = msg => OWP.directInvites?.onRoomInvite(msg);
  h.handleInviteClosed = msg => OWP.directInvites?.onInviteClosed(msg);

  h.handleRoomList = (msg) => {
    state.rooms = msg.payload || [];
    if (!state.inRoom) ui.updateRoomListUI();
    ui.renderHomeWatchParties();
  };

  h.handleClientHello = (msg) => {
    if (msg.payload && msg.payload.client_id) {
      state.clientId = msg.payload.client_id;
      ui.render();
    }
  };

  h.handleAuthSuccess = (msg) => {
    state.serverFeatures = msg.payload?.features || [];
    if (!state.serverFeatures.includes('shared_playback_control')) state.sharedPlaybackControl = false;
    if (state.inRoom && ui.updateParticipantList) ui.updateParticipantList();
    if (!state.serverFeatures.includes('room_permissions')) {
      state.roomPermissions = { seek: false, change_media: false, edit_queue: false };
      state.roomPermissionsReceived = false;
    }
    if (state.connectionPhase !== 'authenticated' && OWP.actions?.handleAuthenticatedConnection) {
      OWP.actions.handleAuthenticatedConnection();
    }
    OWP.savedSessions?.onAuthenticated();
    OWP.directInvites?.onAuthenticated();
  };

  h.handleRoomCapabilities = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    state.sharedPlaybackControl = state.serverFeatures.includes('shared_playback_control')
      && msg.payload.features.includes('shared_playback_control');
    if (ui.updateRoomRoleControls) ui.updateRoomRoleControls();
  };

  h.handleRoomPermissions = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId || !state.serverFeatures.includes('room_permissions')) return;
    const previous = state.roomPermissions;
    const first = !state.roomPermissionsReceived;
    state.roomPermissions = { ...msg.payload };
    state.roomPermissionsReceived = true;
    if (!first && !state.isHost && ui.showToast) {
      const changed = Object.keys(state.roomPermissions).filter(key => previous[key] !== state.roomPermissions[key]);
      if (changed.length === 1) {
        const key = changed[0];
        const suffix = state.roomPermissions[key] ? 'On' : 'Off';
        const names = { seek: 'Seek', change_media: 'ChangeMedia', edit_queue: 'EditQueue' };
        ui.showToast(t(`guestPermission${names[key]}${suffix}`));
      } else if (changed.length > 1) {
        ui.showToast(t('guestPermissionsChanged'));
      }
    }
    if (ui.updateGuestControls) ui.updateGuestControls();
    if (ui.updateQueue) ui.updateQueue();
    if (ui.updateRoomPermissions) ui.updateRoomPermissions();
  };

  h.handleRoomAdministrator = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId || !state.serverFeatures.includes('room_administrator')) return;
    state.administratorParticipantIds = msg.payload.participant_ids;
    state.administratorUserId = msg.payload.user_id;
    state.isAdministrator = !state.isHost && state.administratorParticipantIds.includes(state.clientId);
    ui.updateParticipantList?.();
    ui.updateGuestControls?.();
    ui.updateQueue?.();
    ui.updateRoomRoleControls?.();
  };

  h.handleParticipantsUpdate = (msg) => {
    state.participantCount = msg.payload.participant_count;
    if (state.inRoom) ui.updateParticipantList();
    if (state.lastParticipantCount && state.participantCount > state.lastParticipantCount) {
      ui.showToast(t('participantJoined'));
    }
    state.lastParticipantCount = state.participantCount;
    OWP.directInvites?.onMembersChanged();
  };

  h.handleClientLeft = (msg) => {
    if (OWP.start?.onClientLeft && msg.client) OWP.start.onClientLeft(msg.client);
    if (msg.payload?.participant_count !== undefined) {
      state.participantCount = msg.payload.participant_count;
      if (state.inRoom) {
        ui.updateParticipantList();
        const moderation = state.pendingModerations.find(request => request.id === msg.client);
        state.pendingModerations = state.pendingModerations.filter(request => request.id !== msg.client);
        ui.showToast(moderation
          ? t(moderation.block ? 'participantBlocked' : 'participantRemoved', { name: moderation.name })
          : t('participantLeft'));
      }
      state.lastParticipantCount = state.participantCount;
      OWP.directInvites?.onMembersChanged();
    }
  };

  h.handleQueueState = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    state.queueItems = msg.payload.items;
    state.queueCurrent = msg.payload.current;
    state.queueCountdownUntil = msg.payload.countdown_until || 0;
    state.queueLastAdded = msg.payload.last_added;
    state.queueReceived = true;
    if (ui.updateQueue) ui.updateQueue();
    if (OWP.queue?.onQueueState) OWP.queue.onQueueState();
  };

  h.handleQueueDetails = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    const previous = state.queueSuggestions;
    state.queueSuggestions = msg.payload.suggestions;
    state.queueUnavailable = msg.payload.unavailable;
    if (OWP.queue?.onQueueDetails) OWP.queue.onQueueDetails(previous);
    if (ui.updateQueue) ui.updateQueue();
  };

  h.handleQueueStop = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    state.queueStop = msg.payload.stop;
    if (ui.updateQueue) ui.updateQueue();
    if (OWP.queue?.onQueueStop) OWP.queue.onQueueStop();
  };

  // Who will be right back. The chat says who left and who returned, but
  // nothing about those already away when this member entered.
  h.handleAway = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId || !state.serverFeatures.includes('away')) return;
    const before = new Set(state.away.map(member => member.client));
    const first = !state.awayReceived;
    state.away = msg.payload.members;
    state.awayReceived = true;
    if (!first) {
      state.awayChangedAt = OWP.utils.nowMs();
      const line = (key, name) => OWP.chat?.system?.(t(key, { name: name || t('anonymous') }));
      state.away.filter(member => !before.has(member.client)).forEach(member => line('awayOne', member.name));
      if (msg.payload.returned !== null) line('awayReturned', msg.payload.returned);
    }
    ui.updateAway?.();
    ui.updateQueue?.();
    ui.updateStartLabel?.();
    ui.updateParticipantList?.();
  };

  h.handleStartState = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    if (OWP.start?.onStartState) OWP.start.onStartState(msg.payload);
  };

  h.handleChatHistory = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    if (OWP.chat?.loadHistory) OWP.chat.loadHistory(msg.payload.messages);
  };

  h.handleParticipantList = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    // The statuses and tracks for this list follow in participant_statuses
    // and participant_tracks.
    state.participants = msg.payload.participants.map(participant => ({
      ...(participant.id ? { id: participant.id } : {}),
      ...(participant.user_id ? { userId: participant.user_id } : {}),
      name: participant.name,
      isHost: participant.is_host,
      status: null,
      tracks: null
    }));
    if (state.participants.every(participant => participant.id)) {
      OWP.chatTyping?.prune(state.participants.map(participant => participant.id));
    }
    ui.updateParticipantList();
  };

  // Statuses in participant_list order; a list of another length belongs to
  // another version of the list and is ignored. Receiving it also tells that
  // this server accepts participant_status (an older one would answer with an
  // error).
  h.handleParticipantStatuses = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    state.statusesRoomId = msg.room;
    const { statuses } = msg.payload;
    if (statuses.length !== state.participants.length) return;
    state.participants = state.participants.map((participant, index) => ({ ...participant, status: statuses[index] }));
    ui.updateParticipantList();
  };

  // Tracks in participant_list order, as for the statuses.
  h.handleParticipantTracks = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    const { tracks } = msg.payload;
    if (tracks.length !== state.participants.length) return;
    state.participants = state.participants.map((participant, index) => ({ ...participant, tracks: tracks[index] }));
    ui.updateParticipantList();
  };

  h.handleHostChanged = (msg) => {
    if (!state.inRoom || msg.room !== state.roomId) return;
    state.hostControlAcks = [];
    const becameHost = msg.payload.host_id === state.clientId;
    state.isHost = becameHost;
    state.isAdministrator = !becameHost && state.administratorParticipantIds.includes(state.clientId);
    state.roomHostId = msg.payload.host_id;
    if (becameHost && OWP.actions?.resetDriftCorrection) {
      OWP.actions.resetDriftCorrection();
    }
    if (becameHost && OWP.playback?.syncPromotedGuest) {
      OWP.playback.syncPromotedGuest(state.currentVideoElement || OWP.utils.getVideo());
    }
    if (OWP.queue?.refresh) OWP.queue.refresh();
    ui.render();
    if (ui.updateParticipantList) ui.updateParticipantList();
    if (ui.updateRoomRoleControls) ui.updateRoomRoleControls();
    ui.showToast(becameHost ? t('youAreHost') : t('nowHost', { name: msg.payload.host_name }));
  };

  h.handleRoomClosed = (msg) => {
    if (OWP.actions?.cancelRoomRejoin) OWP.actions.cancelRoomRejoin();
    if (OWP.actions?.resetRoomState) OWP.actions.resetRoomState();
    else {
      state.inRoom = false;
      state.roomId = '';
    }
    const rawReason = msg.payload?.reason;
    const reason = OWP.i18n.localizeRoomClosedReason(rawReason);
    const moderationNotice = OWP.i18n.isModerationRoomClosedReason(rawReason);
    if (moderationNotice) ui.showToast(reason, { duration: 6000 });
    else ui.showToast(reason);
    ui.render();
  };

  const ROOM_LIMIT_CODES = ['ROOM_LIMIT_REACHED', 'USER_ROOM_LIMIT_REACHED'];

  h.handleError = (msg) => {
    // A refused creation changes nothing on the server: a join or an invite
    // that is still waiting stays as it is.
    if (ROOM_LIMIT_CODES.includes(msg.payload?.code)) {
      state.createRoomPending = false;
      ui.showToast(OWP.i18n.localizeServerError(msg.payload.code, msg.payload.message));
      return;
    }
    // A refused invitation changes nothing else either.
    if (OWP.directInvites?.onError(msg)) return;
    if (OWP.savedSessions?.onGenericError(msg)) return;
    if (state.pendingJoin && (!msg.room || msg.room === state.pendingJoin.roomId)) {
      state.joinTarget = '';
      state.pendingJoin = null;
      if (!state.inRoom) state.roomId = '';
      state.desiredRoomId = '';
      ui.updateRoomListUI();
    }
    const message = OWP.i18n.localizeServerError(msg.payload?.code, msg.payload?.message);
    console.error('[OpenWatchParty] Server error:', msg.payload?.code, msg.payload?.message);
    state.pendingModerations = [];
    if (state.inviteJoinPending) {
      // A bad or expired invite must fall back to the normal room list.
      state.inviteJoinPending = false;
      if (OWP.actions?.resetRoomState) OWP.actions.resetRoomState();
      ui.showToast(message);
      ui.render();
      return;
    }
    if (state.rejoinPending && OWP.actions?.failRoomRejoin) {
      OWP.actions.failRoomRejoin(message);
      return;
    }
    if (msg.payload?.code === 'BLOCKED_FROM_ROOM') {
      if (OWP.actions?.resetRoomState) OWP.actions.resetRoomState();
      ui.showToast(message);
      ui.render();
      return;
    }
    ui.showToast(message);
  };
})();
