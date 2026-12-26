#!/usr/bin/env node
// Upgrade the session server the way an installation does: the published image
// saves a room, and the image built from this checkout has to give it back.
// Node 22+ and the Docker CLI; no npm dependencies. It only touches the
// container and the volume it creates.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHmac, randomBytes } from 'node:crypto';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';

const candidate = process.argv[2];
if (!candidate) throw new Error('Usage: upgrade-server.mjs CANDIDATE_IMAGE');
const published = execFileSync(fileURLToPath(new URL('../published-image.sh', import.meta.url)), { encoding: 'utf8' }).trim();

const PORT = 19100;
const MEDIA = ['0123456789abcdef0123456789abcdef', 'fedcba9876543210fedcba9876543210'];
const FEATURES = ['host_transfer', 'media_queue', 'room_access', 'persistent_rooms'];
const name = `owp-upgrade-server-${process.pid}`;
const secret = randomBytes(32).toString('base64');
const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] }).trim();

function token() {
  const encode = value => Buffer.from(JSON.stringify(value)).toString('base64url');
  const now = Math.floor(Date.now() / 1000);
  const unsigned = `${encode({ alg: 'HS256', typ: 'JWT' })}.${encode({
    sub: 'a'.repeat(32), name: 'Upgrade', aud: 'OpenWatchParty', iss: 'Jellyfin', iat: now, exp: now + 600
  })}`;
  return `${unsigned}.${createHmac('sha256', secret).update(unsigned).digest('base64url')}`;
}

async function start(image) {
  docker('run', '-d', '--name', name, '-p', `127.0.0.1:${PORT}:3000`, '-v', `${name}:/data/openwatchparty`,
    '-e', `JWT_SECRET=${secret}`, '-e', 'ALLOW_INSECURE_NO_AUTH=false', '-e', 'ALLOWED_ORIGINS=*',
    '-e', 'PERSISTENT_ROOMS_DIR=/data/openwatchparty', image);
  for (let attempt = 0; attempt < 30; attempt++) {
    const health = await fetch(`http://127.0.0.1:${PORT}/health`).then(r => r.json()).catch(() => null);
    if (health?.status === 'ok') return health.version;
    await delay(1000);
  }
  throw new Error(`${image} did not start:\n${docker('logs', '--tail', '50', name)}`);
}

function stop() {
  docker('stop', '--time', '10', name);
  docker('rm', name);
}

async function connect() {
  const socket = new WebSocket(`ws://127.0.0.1:${PORT}/ws`);
  const seen = [];
  const waiting = [];
  socket.addEventListener('message', event => {
    const message = JSON.parse(event.data);
    seen.push(message);
    for (const waiter of [...waiting]) waiter(message);
  });
  const wait = (type, accept = () => true) => new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(
      `No ${type}. Received: ${seen.map(m => `${m.type}${m.payload?.code ? `(${m.payload.code})` : ''}`).join(', ')}`)), 10_000);
    const waiter = message => {
      if (message.type !== type || !accept(message)) return;
      clearTimeout(timer);
      waiting.splice(waiting.indexOf(waiter), 1);
      resolve(message);
    };
    waiting.push(waiter);
  });
  // Send and wait: the listener is there before the server can answer.
  const ask = (type, payload, answer, { room, accept } = {}) => {
    const reply = wait(answer, accept);
    socket.send(JSON.stringify({ type, ...(room ? { room } : {}), payload, ts: Date.now() }));
    return reply;
  };
  await wait('client_hello');
  await ask('auth', { token: token(), protocol_version: 1, features: FEATURES }, 'auth_success');
  return { ask, close: () => socket.close() };
}

const listSaved = async client => (await client.ask('list_saved_sessions', { request_id: 'list' }, 'saved_sessions')).payload.sessions;

docker('pull', '-q', published);
docker('volume', 'create', name);
try {
  const before = await start(published);
  let client = await connect();
  const created = await client.ask('create_room', { media_id: MEDIA[0], start_pos: 754 }, 'room_state');
  await client.ask('queue_add', { items: MEDIA.slice(1).map(id => ({ id, title: 'Second film' })) }, 'queue_state',
    { room: created.room, accept: m => m.payload.items.length >= 1 });
  await client.ask('save_room_session', { request_id: 'save' }, 'saved_session_result', { room: created.room });
  const saved = await listSaved(client);
  assert.equal(saved.length, 1, `${before} did not save the room`);
  client.close();
  stop();
  console.log(`PASS published ${before} saved a room at ${saved[0].position} s with ${saved[0].queue_count} queued items`);

  const after = await start(candidate);
  client = await connect();
  const found = await listSaved(client);
  const summary = ({ id, media_id, position, queue_count }) => ({ id, media_id, position, queue_count });
  assert.deepEqual(found.map(summary), saved.map(summary), `${after} does not list the room ${before} saved`);
  console.log(`PASS candidate ${after} lists the same room`);
  const resumed = await client.ask('resume_saved_session', { request_id: 'resume', id: saved[0].id }, 'room_state');
  assert.equal(resumed.payload.media_id, MEDIA[0]);
  assert.ok(Math.abs(resumed.payload.state.position - saved[0].position) < 1, 'The room resumed at another position');
  console.log(`PASS candidate ${after} resumes it at ${resumed.payload.state.position} s`);
  client.close();
} catch (error) {
  console.log(`FAIL server upgrade: ${error.message.split('\n')[0]}`);
  console.log(error.stack);
  process.exitCode = 1;
} finally {
  try { docker('rm', '-f', name); } finally { docker('volume', 'rm', '-f', name); }
}
