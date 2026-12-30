const { describe, it, beforeEach } = require('node:test');
const assert = require('node:assert/strict');
const OWP = require('./setup.js');
const { FakeDocument } = require('./fake-dom.js');

globalThis.document = new FakeDocument();
OWP.ui = {};
require('../chat/messages.js');
require('../chat/mentions.js');
require('../chat/timestamps.js');

let video;
let container;

const say = (text, extra = {}) => {
  OWP.chat.receive({ client: 'other', payload: { username: 'Ana', text }, ...extra });
  return container.children.at(-1);
};
const minutes = (root = container) => root.querySelectorAll('.owp-chat-timestamp');
const rows = () => container.querySelectorAll('.owp-chat-seek');
const expanded = button => button.getAttribute('aria-expanded');
const found = text => OWP.timestamps.segments(text).filter(part => part.seconds !== null).map(part => part.text);

beforeEach(() => {
  globalThis.document = new FakeDocument();
  container = document.createElement('div');
  container.id = 'owp-chat-messages';
  document.body.appendChild(container);
  video = { currentTime: 0, duration: 238 };
  OWP.utils.getVideo = () => video;
  Object.assign(OWP.state, {
    inRoom: true, isHost: true, isAdministrator: false, clientId: 'me', userName: 'testhost',
    participants: [], roomPermissions: { seek: false, change_media: false, edit_queue: false }
  });
  OWP.chat.messages = [];
  OWP.chat.unreadCount = 0;
  OWP.chat.isChatVisible = () => true;
  OWP.chat.updateBadge = () => {};
});

describe('minutes in a chat text', () => {
  it('finds m:ss, mm:ss, mmm:ss and h:mm:ss with their seconds', () => {
    const seconds = text => OWP.timestamps.segments(text).find(part => part.seconds !== null).seconds;
    assert.equal(seconds('0:45'), 45);
    assert.equal(seconds('00:15'), 15);
    assert.equal(seconds('12:34'), 754);
    assert.equal(seconds('123:45'), 7425);
    assert.equal(seconds('1:02:33'), 3753);
    assert.equal(seconds('01:23:45'), 5025);
    assert.deepEqual(found('Check 0:30, 12:34 or 1:05:00'), ['0:30', '12:34', '1:05:00']);
  });

  it('keeps the whole text, as typed', () => {
    const parts = OWP.timestamps.segments('See (12:34)! Then 0:45.');
    assert.equal(parts.map(part => part.text).join(''), 'See (12:34)! Then 0:45.');
    assert.deepEqual(OWP.timestamps.segments('no minutes here'), [{ text: 'no minutes here', seconds: null }]);
  });

  it('counts a minute next to punctuation, and both ends of a range', () => {
    assert.deepEqual(found('12:34.'), ['12:34']);
    assert.deepEqual(found('(12:34),'), ['12:34']);
    assert.deepEqual(found('mirá 1:12, qué locura'), ['1:12']);
    assert.deepEqual(found('1:10-1:20'), ['1:10', '1:20']);
    assert.deepEqual(found('1:10-1:20-1:30.'), ['1:10', '1:20', '1:30']);
    assert.deepEqual(found('-1:10 / 1:20-'), ['1:10', '1:20']);
  });

  it('leaves scores, ratios, addresses, dates and words alone', () => {
    for (const text of [
      'The game ended 2:1', 'ratio 16:9', 'time 12:65', 'bad 1:70:30', 'mac 00:11:22:33:44:55',
      'proxy 192.168.1.1:8080', '1.1.1.1:8080', 'date 2024:05:12', '2024-05-12:30', 'foo12:34', '12:34bar',
      'é12:34', '12:34_', '12:345', '1234:56', ':12:34', '12:34:', '3.12:34', '12:34,5', '12:34/2',
      '5/12:34', '1:10-20', '2-1:10', '1:10-1:20-5', '5-1:10-1:20'
    ]) {
      assert.deepEqual(found(text), [], text);
    }
  });
});

describe('minutes in the chat', () => {
  it('renders each minute as a button with the typed text', () => {
    const message = say('mirá 1:12 y 0:35');
    assert.deepEqual(minutes(message).map(button => [button.tagName, button.type, button.textContent]),
      [['BUTTON', 'button', '1:12'], ['BUTTON', 'button', '0:35']]);
    assert.equal(message.querySelector('.owp-chat-text').textContent, 'mirá 1:12 y 0:35');
    assert.equal(expanded(minutes()[0]), 'false');
  });

  it('parses around a mention and never inside one', () => {
    OWP.state.participants = [{ name: 'Ana 1:12' }];
    say('@testhost 1:12 y @Ana 1:12 0:35');
    assert.deepEqual(container.querySelectorAll('.owp-chat-mention').map(mention => mention.textContent),
      ['@testhost', '@Ana 1:12']);
    assert.deepEqual(minutes().map(button => button.textContent), ['1:12', '0:35']);
  });

  it('leaves SERVER lines as plain text', () => {
    OWP.chat.system('Waiting at 1:12');
    assert.equal(minutes().length, 0);
    assert.equal(container.children[0].querySelector('.owp-chat-text').textContent, 'Waiting at 1:12');
  });

  it('keeps HTML in a message as text', () => {
    const text = '<script>x()</script> at 1:12 <img onerror="x()">';
    const message = say(text);
    assert.equal(message.querySelector('script'), null);
    assert.equal(message.querySelector('img'), null);
    assert.equal(message.querySelector('.owp-chat-text').textContent, text);
  });

  it('is usable by the host, an administrator and a guest who may seek', () => {
    const disabled = () => { say('1:12'); return minutes().at(-1).disabled; };
    assert.equal(disabled(), false);
    OWP.state.isHost = false;
    assert.equal(disabled(), true);
    OWP.state.isAdministrator = true;
    assert.equal(disabled(), false);
    OWP.state.isAdministrator = false;
    OWP.state.roomPermissions.seek = true;
    assert.equal(disabled(), false);
    OWP.state.inRoom = false;
    assert.equal(disabled(), true);
  });

  it('is not usable at or past the end, or without a video of known length', () => {
    say('3:57 3:58 4:00');
    assert.deepEqual(minutes().map(button => button.disabled), [false, true, true]);
    for (const duration of [NaN, Infinity, 0]) {
      video.duration = duration;
      OWP.timestamps.refresh();
      assert.deepEqual(minutes().map(button => button.disabled), [true, true, true], String(duration));
    }
    OWP.utils.getVideo = () => null;
    OWP.timestamps.refresh();
    assert.equal(minutes()[0].disabled, true);
  });

  it('follows a permission change and a duration that arrives late', () => {
    OWP.state.isHost = false;
    video.duration = NaN;
    say('1:12');
    OWP.state.roomPermissions.seek = true;
    OWP.timestamps.refresh();
    assert.equal(minutes()[0].disabled, true);
    video.duration = 238;
    OWP.timestamps.refresh();
    assert.equal(minutes()[0].disabled, false);
    OWP.state.roomPermissions.seek = false;
    OWP.timestamps.refresh();
    assert.equal(minutes()[0].disabled, true);
  });

  it('writes disabled only when it changes, and looks for no video without minutes', () => {
    let asked = 0;
    OWP.utils.getVideo = () => { asked++; return video; };
    say('no minutes');
    OWP.timestamps.refresh();
    assert.equal(asked, 0);
    say('1:12');
    let writes = 0;
    let value = minutes()[0].disabled;
    Object.defineProperty(minutes()[0], 'disabled', { get: () => value, set: next => { writes++; value = next; } });
    OWP.timestamps.refresh();
    assert.equal(writes, 0);
  });
});

describe('seeking from a minute', () => {
  const open = (index = 0) => {
    minutes()[index].click();
    return rows()[0];
  };
  const [go, cancel] = [row => row.children[0], row => row.children[1]];

  it('asks first, under the message text', () => {
    const message = say('mirá 1:12');
    const row = open();
    assert.equal(video.currentTime, 0);
    assert.equal(row.parentNode, message);
    assert.equal(row.previousSibling, message.querySelector('.owp-chat-text'));
    assert.equal(row.getAttribute('role'), 'group');
    assert.equal(go(row).textContent, 'Go to 1:12 for everyone');
    assert.equal(go(row).className, 'owp-pill-btn primary');
    assert.equal(cancel(row).textContent, 'Cancel');
    assert.equal(cancel(row).className, 'owp-pill-btn secondary');
    assert.equal(expanded(minutes()[0]), 'true');
    assert.equal(document.activeElement, go(row));
  });

  it('cancels, and gives the focus back to the minute', () => {
    say('1:12');
    cancel(open()).click();
    assert.equal(rows().length, 0);
    assert.equal(video.currentTime, 0);
    assert.equal(expanded(minutes()[0]), 'false');
    assert.equal(document.activeElement, minutes()[0]);
  });

  it('closes on the same minute and moves on another one', () => {
    say('1:12');
    const second = say('0:35');
    open(0);
    minutes()[0].click();
    assert.equal(rows().length, 0);
    open(0);
    open(1);
    assert.equal(rows().length, 1);
    assert.equal(rows()[0].parentNode, second);
    assert.deepEqual(minutes().map(expanded), ['false', 'true']);
  });

  it('confirming sets the video time and closes', () => {
    say('1:12');
    go(open()).click();
    assert.equal(video.currentTime, 72);
    assert.equal(rows().length, 0);
    assert.equal(expanded(minutes()[0]), 'false');
  });

  it('confirming after losing the permission only closes', () => {
    OWP.state.isHost = false;
    OWP.state.roomPermissions.seek = true;
    say('1:12');
    const row = open();
    OWP.state.roomPermissions.seek = false;
    go(row).click();
    assert.equal(video.currentTime, 0);
    assert.equal(rows().length, 0);
  });

  it('a click on a minute that stopped being usable opens nothing', () => {
    say('1:12');
    OWP.state.isHost = false;
    minutes()[0].click();
    assert.equal(rows().length, 0);
  });

  it('closes when the next item is shorter than the minute', () => {
    say('1:12');
    open();
    video.duration = 100;
    OWP.timestamps.refresh();
    assert.equal(rows().length, 1);
    video.duration = 60;
    OWP.timestamps.refresh();
    assert.equal(rows().length, 0);
    assert.equal(expanded(minutes()[0]), 'false');
  });

  it('keeps the chat where it is while asking, and follows new messages otherwise', () => {
    container.scrollHeight = 500;
    say('1:12');
    assert.equal(container.scrollTop, 500);
    open();
    container.scrollTop = 100;
    say('otro');
    assert.equal(container.scrollTop, 100);
    assert.equal(rows().length, 1);
    cancel(rows()[0]).click();
    say('y otro');
    assert.equal(container.scrollTop, 500);
    open();
    OWP.chat.clear();
    assert.equal(rows().length, 0);
  });

  it('scrolls the chat just enough to show the row', () => {
    const prototype = Object.getPrototypeOf(container);
    prototype.getBoundingClientRect = function () {
      return this === container ? { top: 0, bottom: 160 } : { top: 150, bottom: 190 };
    };
    try {
      say('1:12');
      container.scrollTop = 10;
      open();
      assert.equal(container.scrollTop, 40);
    } finally {
      delete prototype.getBoundingClientRect;
    }
  });
});
