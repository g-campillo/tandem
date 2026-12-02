import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import * as mockSdk from './support/mock-sdk.mjs';
import { createHelper } from '../src/host.mjs';
import { NAME_SYSTEM_PROMPT, cleanTitle, namePrompt } from '../src/naming.mjs';

const { queries } = mockSdk;
const SESSION_ID = '11111111-1111-4111-8111-111111111111';
const FIRST_MESSAGE = 'Add a --json flag to the CLI';
const WAIT_MS = 2000;

let project;

before(() => {
  project = fs.mkdtempSync(path.join(os.tmpdir(), 'tandem-naming-'));
});

after(() => {
  fs.rmSync(project, { recursive: true, force: true });
});

/** A helper driven in-process with the mock SDK, collecting every frame it writes. */
function start(env = {}, extra = {}) {
  const frames = [];
  const listeners = new Set();
  const helper = createHelper({
    sdk: mockSdk,
    write: (frame) => {
      frames.push(frame);
      for (const listener of [...listeners]) {
        listener();
      }
    },
    versions: { helper: '1.0.0', sdk: 'mock', claudeCode: 'mock' },
    env,
    onExit: () => {},
    ...extra,
  });
  let nextId = 1;

  function send(frame) {
    const id = frame.id ?? nextId++;
    helper.handle({ v: 1, id, ...frame });
    return id;
  }

  /** Resolves with the first frame from index `from` on that matches, waiting if needed. */
  function waitFor(predicate, from = 0) {
    return new Promise((resolve, reject) => {
      const check = () => {
        const index = frames.findIndex((frame, at) => at >= from && predicate(frame));
        if (index !== -1) {
          listeners.delete(check);
          clearTimeout(timer);
          resolve(frames[index]);
        }
      };
      const timer = setTimeout(() => {
        listeners.delete(check);
        reject(new Error(`timed out; frames so far: ${JSON.stringify(frames)}`));
      }, WAIT_MS);
      listeners.add(check);
      check();
    });
  }

  /** Sends a `name_task` frame and resolves with its reply and the naming query's record. */
  async function name(text = FIRST_MESSAGE, cwd = project) {
    const before = queries.length;
    const id = send({ type: 'name_task', cwd, text });
    const reply = await waitFor(isReply(id));
    const query = queries.slice(before).find((record) => record.options.persistSession === false);
    return { id, reply, query };
  }

  async function open() {
    const id = send({
      type: 'open_session',
      cwd: project,
      session_id: SESSION_ID,
      resume: null,
      use_my_setup: false,
      model: 'default',
      effort: null,
      system_append: 'x',
    });
    const reply = await waitFor(isReply(id));
    return { reply, query: queries.at(-1) };
  }

  return { helper, frames, send, waitFor, name, open };
}

function isReply(id) {
  return (frame) => frame.type === 'reply' && frame.id === id;
}

/** Resolves once `check` returns true, polling, or rejects after a while. */
async function eventually(check) {
  const deadline = Date.now() + WAIT_MS;
  while (!check()) {
    if (Date.now() > deadline) {
      throw new Error('timed out');
    }
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

// --- the title -------------------------------------------------------------------------

test('cleanTitle takes off quotes, labels, Markdown marks and the trailing period', () => {
  for (const [reply, title] of [
    ['"Add a JSON output flag."', 'Add a JSON output flag'],
    ['**Title:** Fix login redirect bug', 'Fix login redirect bug'],
    ['Title: "Fix login redirect bug".', 'Fix login redirect bug'],
    ['\n  \n`Refactor parser module`\nThis names the chat after its topic.', 'Refactor parser module'],
    ['“Speed up test suite”', 'Speed up test suite'],
    ['# Explain lifetime errors', 'Explain lifetime errors'],
    ["'Fix the parser!'", 'Fix the parser'],
    ['Name: Fix the parser', 'Fix the parser'],
    ['Fix   the    parser', 'Fix the parser'],
  ]) {
    assert.equal(cleanTitle(reply), title, reply);
  }
});

test('cleanTitle keeps a title that needs no cleaning as written', () => {
  for (const title of [
    'How does the cache work?',
    'Fix C++ build in v2.1',
    "Rename 'foo'",
    'Title-case converter',
  ]) {
    assert.equal(cleanTitle(title), title);
  }
});

test('cleanTitle cuts a long title to 60 characters at a word', () => {
  assert.equal(
    cleanTitle(
      'Implement asynchronous configuration reloading for every service in the workspace',
    ),
    'Implement asynchronous configuration reloading for every',
  );
  assert.equal(cleanTitle('x'.repeat(70)), 'x'.repeat(60));
});

test('cleanTitle gives null when nothing usable is left', () => {
  for (const reply of ['  "."  ', '', '...', '""', null, 42]) {
    assert.equal(cleanTitle(reply), null, String(reply));
  }
});

test('the naming message fences the first message off as data', () => {
  assert.ok(namePrompt('Add a flag').includes('<message>\nAdd a flag\n</message>'));
});

// --- the query -------------------------------------------------------------------------

test('name_task replies with the title from a one-shot Haiku query without tools or setup', async () => {
  const h = start();
  const { reply, query } = await h.name();
  assert.equal(reply.ok, true, JSON.stringify(reply));
  assert.deepEqual(reply.data, { title: 'Add a JSON output flag' });
  const { options } = query;
  assert.equal(options.model, 'claude-haiku-5-5');
  assert.deepEqual(options.tools, []);
  assert.equal(options.maxTurns, 1);
  assert.equal(options.persistSession, false);
  assert.deepEqual(options.settingSources, []);
  assert.equal(options.strictMcpConfig, true);
  assert.deepEqual(options.thinking, { type: 'disabled' });
  assert.equal(options.systemPrompt, NAME_SYSTEM_PROMPT);
  assert.equal(options.cwd, project);
  for (const key of ['canUseTool', 'hooks', 'mcpServers', 'resume', 'sessionId', 'settings']) {
    assert.equal(options[key], undefined, key);
  }
  assert.deepEqual(
    query.prompts.map((message) => message.message.content),
    [namePrompt(FIRST_MESSAGE)],
  );
  assert.equal(query.closed, true);
  assert.deepEqual(
    h.frames.filter((frame) => frame.type === 'event'),
    [],
  );
});

test('the naming environment has no API key, auth token or provider switch', async () => {
  const h = start({
    ANTHROPIC_API_KEY: 'k',
    ANTHROPIC_AUTH_TOKEN: 't',
    CLAUDE_CODE_USE_BEDROCK: '1',
    PATH: '/usr/bin',
    HOME: '/home/user',
  });
  const { reply, query } = await h.name();
  assert.equal(reply.ok, true, JSON.stringify(reply));
  assert.deepEqual(query.options.env, { PATH: '/usr/bin', HOME: '/home/user' });
});

test('naming leaves an open session alone', async () => {
  const h = start();
  const { reply: opened, query: session } = await h.open();
  assert.equal(opened.ok, true);
  const callsBefore = structuredClone(session.calls);
  const queriesBefore = queries.length;
  const from = h.frames.length;

  const { reply, query } = await h.name();
  assert.equal(reply.ok, true, JSON.stringify(reply));
  assert.notEqual(query, session);
  assert.equal(queries.length, queriesBefore + 1);
  assert.deepEqual(session.calls, callsBefore);
  assert.equal(session.closed, false);
  const between = h.frames.slice(from, h.frames.indexOf(reply));
  assert.deepEqual(
    between.filter((frame) => frame.type === 'event'),
    [],
  );

  const turn = h.send({
    type: 'turn',
    text: 'ok',
    policy: 'discuss',
    model: 'default',
    effort: null,
  });
  const finished = await h.waitFor(
    (frame) => frame.type === 'event' && frame.event === 'turn_finished' && frame.turn === turn,
  );
  assert.equal(finished.status, 'completed');
});

// --- refusals and failures -------------------------------------------------------------

test('an account that would bill an API key gets no name and Claude never reads the message', async () => {
  const { reply, query } = await start({ MOCK_ACCOUNT: 'api_key' }).name();
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'auth_refused');
  assert.equal(query.prompts.length, 0);
  assert.equal(query.closed, true);
});

test('a signed out Claude Code gets no name', async () => {
  const { reply, query } = await start({ MOCK_ACCOUNT: 'signed_out' }).name();
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'auth_refused');
  assert.equal(query.prompts.length, 0);
});

test('a start-up message that names an API key gets no name', async () => {
  const { reply } = await start({ MOCK_INIT_KEY: 'ANTHROPIC_API_KEY' }).name();
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'auth_refused');
});

test('a failed naming query or one without a usable title replies internal', async () => {
  const failed = await start().name('name_fail please');
  assert.equal(failed.reply.ok, false);
  assert.equal(failed.reply.error.code, 'internal');
  assert.equal(failed.query.closed, true);

  const blank = await start().name('name_blank please');
  assert.equal(blank.reply.ok, false);
  assert.equal(blank.reply.error.code, 'internal');
  assert.equal(blank.reply.error.message, 'Claude gave no usable title.');
});

test('a naming query that does not answer in time replies timeout and is closed', async () => {
  const h = start({}, { nameTimeoutMs: 50 });
  const { reply, query } = await h.name('name_hang please');
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'timeout');
  assert.equal(query.closed, true);

  const hello = h.send({ type: 'hello' });
  assert.equal((await h.waitFor(isReply(hello))).ok, true);
});

test('a name_task without an absolute cwd or a text is a bad request and starts nothing', async () => {
  const h = start();
  for (const frame of [
    { cwd: 'relative/project', text: FIRST_MESSAGE },
    { cwd: project },
    { cwd: project, text: '  \n ' },
  ]) {
    const before = queries.length;
    const id = h.send({ type: 'name_task', ...frame });
    const reply = await h.waitFor(isReply(id));
    assert.equal(reply.ok, false, JSON.stringify(frame));
    assert.equal(reply.error.code, 'bad_request', JSON.stringify(frame));
    assert.equal(queries.length, before, JSON.stringify(frame));
  }
});

test('closing the helper ends a running naming with an internal error', async () => {
  const h = start();
  const before = queries.length;
  const id = h.send({ type: 'name_task', cwd: project, text: 'name_hang please' });
  await eventually(() => queries.length > before && queries.at(-1).prompts.length === 1);
  const query = queries.at(-1);

  h.helper.close();
  const reply = await h.waitFor(isReply(id));
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'internal');
  assert.equal(query.closed, true);
});
