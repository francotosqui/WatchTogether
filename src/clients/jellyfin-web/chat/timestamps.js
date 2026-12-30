(() => {
  const OWP = window.OpenWatchParty = window.OpenWatchParty || {};
  const state = OWP.state;
  const t = OWP.i18n.t;

  // h:mm:ss, or m:ss with up to three digits of minutes.
  const CLOCK = /\d{1,2}:[0-5]\d:[0-5]\d|\d{1,3}:[0-5]\d/g;
  const WORD = /[\p{L}\p{N}_]/u;
  const DIGIT = /\d/;
  const JOINERS = '.,/-';
  const MINUTES = '#owp-chat-messages .owp-chat-timestamp';
  const ROW = '#owp-chat-messages .owp-chat-seek';

  // Part of a longer word or number: "foo1:12", "00:11:22:33".
  const touches = character => Boolean(character) && (character === ':' || WORD.test(character));
  // Joined to a digit, as in an address or a date: "1.1.1.1:80", "05-12:30".
  const joined = (text, at, step) => JOINERS.includes(text[at]) && DIGIT.test(text[at + step] || '');

  const findMinutes = text => {
    const found = [...text.matchAll(CLOCK)]
      .map(match => ({ start: match.index, end: match.index + match[0].length }))
      .filter(({ start, end }) => !touches(text[start - 1]) && !touches(text[end]));
    const minutes = [];
    for (let first = 0; first < found.length;) {
      // A range such as "1:10-1:20" is judged by its outer ends.
      let last = first;
      while (text[found[last].end] === '-' && found[last + 1]?.start === found[last].end + 1) last++;
      if (!joined(text, found[first].start - 1, -1) && !joined(text, found[last].end, 1)) {
        minutes.push(...found.slice(first, last + 1));
      }
      first = last + 1;
    }
    return minutes;
  };

  const toSeconds = minute => minute.split(':').reduce((total, part) => total * 60 + Number(part), 0);

  // Splits text into plain parts (seconds: null) and minutes.
  const segments = text => {
    const parts = [];
    let done = 0;
    for (const { start, end } of findMinutes(text)) {
      if (start > done) parts.push({ text: text.slice(done, start), seconds: null });
      const minute = text.slice(start, end);
      parts.push({ text: minute, seconds: toSeconds(minute) });
      done = end;
    }
    if (done < text.length) parts.push({ text: text.slice(done), seconds: null });
    return parts;
  };

  // The minutes before this one can be sought to; 0 when this member may not
  // seek the room or nothing of known length is playing.
  const reach = () => {
    if (!state.inRoom || !(state.isHost || state.isAdministrator || state.roomPermissions.seek)) return 0;
    const duration = OWP.utils.getVideo?.()?.duration;
    return Number.isFinite(duration) && duration > 0 ? duration : 0;
  };
  const usable = seconds => seconds < reach();

  const openRow = () => document.querySelector(ROW);
  const openMinute = () => document.querySelector(`${MINUTES}[aria-expanded="true"]`);

  const close = () => {
    const row = openRow();
    if (!row) return;
    const button = openMinute();
    const hadFocus = row.contains(document.activeElement);
    row.remove();
    button?.setAttribute('aria-expanded', 'false');
    if (hadFocus) button?.focus({ preventScroll: true });
  };

  // Scrolls the chat only, never the page, and no further than the row needs.
  const showRow = row => {
    const container = document.getElementById('owp-chat-messages');
    const view = container.getBoundingClientRect?.();
    const box = row.getBoundingClientRect?.();
    if (!view || !box) return;
    if (box.bottom > view.bottom) container.scrollTop += box.bottom - view.bottom;
    else if (box.top < view.top) container.scrollTop -= view.top - box.top;
  };

  const pill = (kind, label, onClick) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = `owp-pill-btn ${kind}`;
    button.textContent = label;
    button.addEventListener('click', onClick);
    return button;
  };

  // The room follows the video's own seek, as it does the position bar's.
  const seek = seconds => {
    if (usable(seconds)) OWP.utils.getVideo().currentTime = seconds;
    close();
  };

  // Asks first: a click in the chat must not move everyone by accident.
  const ask = (button, seconds) => {
    const wasOpen = button.getAttribute('aria-expanded') === 'true';
    close();
    if (wasOpen || !usable(seconds)) return;
    const message = button.closest('.owp-chat-message');
    const text = button.closest('.owp-chat-text');
    const row = document.createElement('div');
    row.className = 'owp-chat-seek';
    row.setAttribute('role', 'group');
    const go = pill('primary', t('seekRoomTo', { time: button.textContent }), () => seek(seconds));
    row.append(go, pill('secondary', t('cancel'), close));
    message.insertBefore(row, text.nextSibling);
    button.setAttribute('aria-expanded', 'true');
    go.focus({ preventScroll: true });
    showRow(row);
  };

  const createMinute = ({ text, seconds }) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'owp-chat-timestamp';
    button.textContent = text;
    button.dataset.seconds = String(seconds);
    button.disabled = !usable(seconds);
    button.setAttribute('aria-expanded', 'false');
    button.addEventListener('click', () => ask(button, seconds));
    return button;
  };

  const append = (element, text) => {
    for (const part of segments(text)) {
      element.appendChild(part.seconds === null ? document.createTextNode(part.text) : createMinute(part));
    }
  };

  // Permissions, the host and the video change under the minutes on screen.
  const refresh = () => {
    const buttons = document.querySelectorAll(MINUTES);
    if (!buttons.length) return;
    const limit = reach();
    for (const button of buttons) {
      const disabled = !(Number(button.dataset.seconds) < limit);
      if (button.disabled !== disabled) button.disabled = disabled;
    }
    if (openMinute()?.disabled) close();
  };

  const isOpen = () => Boolean(openRow());

  OWP.timestamps = { segments, append, refresh, isOpen };
})();
