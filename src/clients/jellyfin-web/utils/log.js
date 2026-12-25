(() => {
  const OWP = window.OpenWatchParty = window.OpenWatchParty || {};
  const utils = OWP.utils = OWP.utils || {};
  const state = OWP.state;

  // The server closes a connection that sends more than 30 messages in a
  // second, whatever they are. A few quick seeks log a lot, and so does a
  // while offline, so entries go out a few at a time and the rest wait.
  const LOG_BURST = 3;
  const LOG_WINDOW_MS = 1000;
  let windowSocket = null;
  let windowStart = -Infinity;
  let sentInWindow = 0;
  let flushTimer = null;

  const formatLogValue = (k, v) => {
    if (typeof v === 'number') {
      if (k.includes('pos') || k === 'actual' || k === 'expected' || k === 'drift') {
        return `${k}=${v.toFixed(2)}s`;
      }
      if (k === 'rate') {
        return `${k}=${v.toFixed(2)}x`;
      }
      if (k.includes('offset') || k.includes('delay') || k.includes('rtt')) {
        return `${k}=${v >= 0 ? '+' : ''}${Math.round(v)}ms`;
      }
      return `${k}=${v}`;
    }
    return `${k}=${v}`;
  };

  const sendLog = (entry) => {
    if (!state.ws || state.ws.readyState !== 1) return false;
    try {
      state.ws.send(JSON.stringify({
        type: 'client_log',
        payload: { category: entry.category, message: entry.message },
        ts: entry.ts
      }));
      return true;
    } catch (e) {
      console.warn('[OWP] Failed to send log:', e.message);
      return false;
    }
  };

  const flushLogBuffer = () => {
    if (flushTimer) OWP.timers.clear(flushTimer);
    flushTimer = null;
    if (!state.ws || state.ws.readyState !== 1) return;
    const now = utils.nowMs();
    // The server counts per connection. A clock that went back also starts over.
    if (state.ws !== windowSocket || now < windowStart || now - windowStart >= LOG_WINDOW_MS) {
      windowSocket = state.ws;
      windowStart = now;
      sentInWindow = 0;
    }
    while (state.logBuffer.length > 0 && sentInWindow < LOG_BURST) {
      if (!sendLog(state.logBuffer[0])) return;
      state.logBuffer.shift();
      sentInWindow++;
    }
    if (state.logBuffer.length > 0) {
      flushTimer = OWP.timers.setTimeout(flushLogBuffer, windowStart + LOG_WINDOW_MS - now, 'connection');
    }
  };

  const log = (category, data) => {
    const parts = Object.entries(data).map(([k, v]) => formatLogValue(k, v));
    const message = parts.join(' ');
    console.log(`[OWP:${category}] ${message}`);

    if (state.logBuffer.length < state.logBufferMax) {
      state.logBuffer.push({ category, message, ts: utils.nowMs() });
    }
    flushLogBuffer();
  };

  Object.assign(utils, { log, flushLogBuffer });
})();
