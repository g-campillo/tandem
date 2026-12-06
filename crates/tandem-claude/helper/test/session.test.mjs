import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import * as mockSdk from './support/mock-sdk.mjs';
import { createHelper } from '../src/host.mjs';
import { commandList, consumedUuids, turnContinues, unreadNotice } from '../src/session.mjs';
import { CHECK_EDIT_MESSAGE, ME_BUILDS_EDIT_MESSAGE, OUTSIDE_PROJECT_MESSAGE, editRefusal } from '../src/policy.mjs';
import { cutSubagentText } from '../src/session.mjs';
import { answeredInput, questionRequest } from '../src/questions.mjs';

const { queries, QUESTION_INPUT, TOOLS_MODEL } = mockSdk;
const SESSION_ID = '11111111-1111-4111-8111-111111111111';
const RATE_LIMIT_TEXT = "Your Claude plan's usage limit was reached. Try again later.";
const WAIT_MS = 2000;

let project;
let outside;

before(() => {
  project = fs.mkdtempSync(path.join(os.tmpdir(), 'tandem-session-'));
  outside = fs.mkdtempSync(path.join(os.tmpdir(), 'tandem-outside-'));
});

after(() => {
  fs.rmSync(project, { recursive: true, force: true });
  fs.rmSync(outside, { recursive: true, force: true });
});

/** A helper driven in-process with the mock SDK, collecting every frame it writes. */
function start(env = {}) {
  const frames = [];
  const exits = [];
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
    onExit: (code) => exits.push(code),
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

  async function open(overrides = {}) {
    const id = send({
      type: 'open_session',
      cwd: project,
      session_id: SESSION_ID,
      resume: null,
      use_my_setup: false,
      model: 'default',
      effort: null,
      system_append: 'x',
      ...overrides,
    });
    const reply = await waitFor(isReply(id));
    return { reply, query: queries.at(-1) };
  }

  function turn(text, policy = 'discuss', extra = {}) {
    return send({ type: 'turn', text, policy, model: 'default', effort: null, ...extra });
  }

  /** Starts a `hold` turn and waits until it has started. */
  async function holdTurn(policy, extra = {}) {
    const id = turn('hold', policy, extra);
    await waitFor(isEvent('turn_started', { turn: id }));
    return id;
  }

  async function interruptTurn(turnId) {
    send({ type: 'interrupt' });
    return waitFor(isEvent('turn_finished', { turn: turnId }));
  }

  return { helper, frames, exits, send, waitFor, open, turn, holdTurn, interruptTurn };
}

function isReply(id) {
  return (frame) => frame.type === 'reply' && frame.id === id;
}

function isEvent(name, fields = {}) {
  return (frame) =>
    frame.type === 'event' &&
    frame.event === name &&
    Object.entries(fields).every(([key, value]) => frame[key] === value);
}

function isRequest(kind) {
  return (frame) => frame.type === 'request' && frame.request === kind;
}

/** Every key and string value reachable from `value`, skipping functions. */
function everything(value, seen = new Set()) {
  if (value === null || typeof value !== 'object' || seen.has(value)) {
    return typeof value === 'string' ? [value] : [];
  }
  seen.add(value);
  return Object.entries(value).flatMap(([key, inner]) => [key, ...everything(inner, seen)]);
}

function hookOf(query) {
  return query.options.hooks.PreToolUse[0].hooks[0];
}

function writeInput(file) {
  return { hook_event_name: 'PreToolUse', tool_name: 'Write', tool_input: { file_path: file } };
}

// --- options ---------------------------------------------------------------------------

test('the SDK environment has no API key, auth token or provider switch', async () => {
  const h = start({
    ANTHROPIC_API_KEY: 'k',
    ANTHROPIC_AUTH_TOKEN: 't',
    CLAUDE_CODE_USE_BEDROCK: '1',
    PATH: '/usr/bin',
    HOME: '/home/user',
  });
  const { reply, query } = await h.open();
  assert.equal(reply.ok, true);
  assert.deepEqual(query.options.env, { PATH: '/usr/bin', HOME: '/home/user' });
});

test('the session options follow the open_session frame', async () => {
  const h = start();
  const { query } = await h.open();
  const { options } = query;
  assert.equal(options.cwd, project);
  assert.equal(options.includePartialMessages, true);
  assert.equal(typeof options.canUseTool, 'function');
  assert.deepEqual(options.systemPrompt, { type: 'preset', preset: 'claude_code', append: 'x' });
  assert.equal(options.mcpServers.tandem.name, 'tandem');
  assert.deepEqual(options.allowedTools, [
    'Grep',
    'Glob',
    'WebSearch',
    'WebFetch',
    'mcp__tandem__propose_plan',
    'mcp__tandem__show_step',
    'mcp__tandem__report_check',
    'mcp__tandem__step_done',
    'mcp__tandem__read_editor_buffer',
  ]);
  assert.deepEqual(options.disallowedTools, [
    'EnterPlanMode',
    'ExitPlanMode',
    'EnterWorktree',
    'ExitWorktree',
  ]);
  assert.equal(typeof options.stderr, 'function');
  assert.equal(options.hooks.PreToolUse[0].onFailure, 'block');
});

test('use_my_setup true loads the user setup and every skill', async () => {
  const { query } = await start().open({ use_my_setup: true });
  assert.deepEqual(query.options.settingSources, ['user', 'project', 'local']);
  assert.equal(query.options.skills, 'all');
  assert.ok(!('strictMcpConfig' in query.options));
});

test('use_my_setup false loads no settings and only the Tandem MCP server', async () => {
  const { query } = await start().open({ use_my_setup: false });
  assert.deepEqual(query.options.settingSources, []);
  assert.equal(query.options.strictMcpConfig, true);
  assert.ok(!('skills' in query.options));
});

test('a resume value gives resume and no sessionId', async () => {
  const { query } = await start().open({ session_id: null, resume: 'earlier-session' });
  assert.equal(query.options.resume, 'earlier-session');
  assert.ok(!('sessionId' in query.options));
});

test('a session_id gives sessionId and no resume', async () => {
  const { query } = await start().open();
  assert.equal(query.options.sessionId, SESSION_ID);
  assert.ok(!('resume' in query.options));
});

test('model default passes no model; a named model and effort pass through', async () => {
  const plain = await start().open({ model: 'default', effort: null });
  assert.ok(!('model' in plain.query.options));
  assert.ok(!('effort' in plain.query.options));
  const named = await start().open({ model: 'haiku', effort: 'low' });
  assert.equal(named.query.options.model, 'haiku');
  assert.equal(named.query.options.effort, 'low');
});

test('the open_session reply describes the account, models and slash commands', async () => {
  const { reply } = await start().open();
  assert.deepEqual(reply, {
    type: 'reply',
    id: 1,
    ok: true,
    data: {
      auth: { ok: true },
      account: { subscription: 'Claude Ultra', provider: 'firstParty' },
      claude_code_version: '2.1.325',
      models: [
        {
          value: 'default',
          name: 'Default (recommended)',
          description: 'd',
          efforts: ['low', 'high'],
        },
        { value: 'haiku', name: 'Haiku', description: 'h', efforts: [] },
      ],
      commands: [
        {
          name: 'compact',
          description: 'Free up context by summarizing the conversation so far',
          argument_hint: '<optional custom summarization instructions>',
          aliases: [],
        },
        {
          name: 'review',
          description: 'Review a pull request',
          argument_hint: '',
          aliases: ['pr-review'],
        },
      ],
    },
  });
});

test('commandList drops entries without a name and fills what is missing', () => {
  assert.deepEqual(commandList([{ name: '' }, null, { name: 'x', aliases: [1, 'y'] }]), [
    { name: 'x', description: '', argument_hint: '', aliases: ['y'] },
  ]);
  assert.deepEqual(commandList(undefined), []);
  assert.deepEqual(commandList('compact'), []);
});

test('open_session without a project folder or session id is a bad request', async () => {
  const h = start();
  const noCwd = h.send({ type: 'open_session', session_id: SESSION_ID, resume: null });
  const both = h.send({ type: 'open_session', cwd: project, session_id: SESSION_ID, resume: 'r' });
  for (const id of [noCwd, both]) {
    const reply = await h.waitFor(isReply(id));
    assert.equal(reply.ok, false);
    assert.equal(reply.error.code, 'bad_request');
  }
});

// --- account and init gates ------------------------------------------------------------

test('an API-key account is refused and its turns never reach the SDK', async () => {
  const h = start({ MOCK_ACCOUNT: 'api_key' });
  const { reply, query } = await h.open();
  assert.equal(reply.ok, true);
  assert.equal(reply.data.auth.ok, false);
  assert.equal(reply.data.auth.reason, 'not_subscription');
  const id = h.turn('hello');
  const turnReply = await h.waitFor(isReply(id));
  assert.equal(turnReply.ok, false);
  assert.equal(turnReply.error.code, 'auth_refused');
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(query.prompts, []);
  assert.ok(!h.frames.some(isEvent('turn_started')));
  assert.ok(!h.frames.some(isEvent('session_closed')));
});

test('a signed-out account is refused as signed_out', async () => {
  const { reply } = await start({ MOCK_ACCOUNT: 'signed_out' }).open();
  assert.equal(reply.data.auth.ok, false);
  assert.equal(reply.data.auth.reason, 'signed_out');
});

test('a turn that starts with an API key is refused and so are later turns', async () => {
  const h = start({ MOCK_INIT_KEY: 'ANTHROPIC_API_KEY' });
  const { reply } = await h.open();
  assert.equal(reply.data.auth.ok, true);
  const id = h.turn('hello');
  const refused = await h.waitFor(isEvent('auth_refused'));
  assert.equal(refused.reason, 'not_subscription');
  assert.equal(refused.detail, 'Claude Code started with an API key (ANTHROPIC_API_KEY).');
  const finished = await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.equal(finished.status, 'error');
  assert.equal(finished.error, refused.detail);
  const later = h.turn('hello');
  const laterReply = await h.waitFor(isReply(later));
  assert.equal(laterReply.error.code, 'auth_refused');
  await new Promise((resolve) => setImmediate(resolve));
  assert.ok(!h.frames.some(isEvent('session_closed')));
  assert.ok(!h.frames.some(isEvent('assistant_text')));
});

test('a missing conversation to resume replies resume_failed', async () => {
  const h = start();
  const { reply } = await h.open({ session_id: null, resume: 'missing-session' });
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'resume_failed');
  assert.match(reply.error.message, /No conversation found with session ID/);
});

// --- PreToolUse hook -------------------------------------------------------------------

test('the hook denies edits in a guided turn and stays silent in a takeover turn', async () => {
  const h = start();
  const { query } = await h.open();
  const hook = hookOf(query);

  const guided = await h.holdTurn('guided');
  assert.deepEqual(await hook(writeInput('a.txt'), 'toolu_1', {}), {
    hookSpecificOutput: {
      hookEventName: 'PreToolUse',
      permissionDecision: 'deny',
      permissionDecisionReason: ME_BUILDS_EDIT_MESSAGE,
    },
  });
  await h.interruptTurn(guided);

  const takeover = await h.holdTurn('takeover');
  assert.deepEqual(await hook(writeInput('a.txt'), 'toolu_2', {}), {});
  assert.deepEqual(await hook(writeInput(path.join(outside, 'b.txt')), 'toolu_3', {}), {
    hookSpecificOutput: {
      hookEventName: 'PreToolUse',
      permissionDecision: 'deny',
      permissionDecisionReason: OUTSIDE_PROJECT_MESSAGE,
    },
  });
  await h.interruptTurn(takeover);
});

test('the hook treats a call outside any turn as discuss and denies on an internal error', async () => {
  const { query } = await start().open();
  const hook = hookOf(query);
  const idle = await hook(writeInput('a.txt'), 'toolu_1', {});
  assert.equal(idle.hookSpecificOutput.permissionDecision, 'deny');
  assert.deepEqual(await hook({ hook_event_name: 'PreToolUse' }, 'toolu_2', {}), {
    hookSpecificOutput: {
      hookEventName: 'PreToolUse',
      permissionDecision: 'deny',
      permissionDecisionReason: 'Tandem could not check this action.',
    },
  });
});

// --- canUseTool ------------------------------------------------------------------------

function signal() {
  return new AbortController().signal;
}

test('canUseTool denies an edit in a check turn without asking the host', async () => {
  const h = start();
  const { query } = await h.open();
  const id = await h.holdTurn('check');
  const result = await query.options.canUseTool(
    'Edit',
    { file_path: path.join(project, 'a.txt') },
    { signal: signal() },
  );
  assert.deepEqual(result, {
    behavior: 'deny',
    message: CHECK_EDIT_MESSAGE,
    decisionClassification: 'user_reject',
  });
  assert.ok(!h.frames.some(isRequest('permission')));
  await h.interruptTurn(id);
});

test('canUseTool denies a takeover edit outside the project without asking the host', async () => {
  const h = start();
  const { query } = await h.open();
  const id = await h.holdTurn('takeover');
  const outsideEdit = await query.options.canUseTool(
    'Write',
    { file_path: path.join(outside, 'a.txt') },
    { signal: signal() },
  );
  const blocked = await query.options.canUseTool(
    'Edit',
    { file_path: path.join(project, 'a.txt') },
    { signal: signal(), blockedPath: path.join(outside, 'b.txt') },
  );
  const missing = await query.options.canUseTool('Edit', {}, { signal: signal() });
  for (const result of [outsideEdit, blocked, missing]) {
    assert.deepEqual(result, {
      behavior: 'deny',
      message: OUTSIDE_PROJECT_MESSAGE,
      decisionClassification: 'user_reject',
    });
  }
  assert.ok(!h.frames.some(isRequest('permission')));
  await h.interruptTurn(id);
});

test('canUseTool asks the host about a takeover edit inside the project', async () => {
  const h = start();
  const { query } = await h.open();
  const id = await h.holdTurn('takeover');
  const file = path.join(project, 'a.txt');
  const pending = query.options.canUseTool('Edit', { file_path: file }, { signal: signal() });
  const request = await h.waitFor(isRequest('permission'));
  assert.equal(request.tool, 'Edit');
  assert.equal(request.title, 'Claude wants to use Edit');
  assert.equal(request.command, null);
  assert.equal(request.path, file);
  h.send({ type: 'response', id: request.id, allow: true });
  assert.equal((await pending).behavior, 'allow');
  await h.interruptTurn(id);
});

test('canUseTool asks the host about Bash and maps allow and deny', async () => {
  const h = start();
  const { query } = await h.open();
  const input = { command: 'npm install left-pad' };

  const allowed = query.options.canUseTool('Bash', input, {
    signal: signal(),
    title: 'Claude wants to run npm install left-pad',
    description: 'Installs a package',
  });
  const first = await h.waitFor(isRequest('permission'));
  assert.deepEqual(first, {
    type: 'request',
    id: 'r1',
    request: 'permission',
    tool: 'Bash',
    title: 'Claude wants to run npm install left-pad',
    detail: 'Installs a package',
    command: 'npm install left-pad',
    path: null,
  });
  h.send({ type: 'response', id: 'r1', allow: true });
  assert.deepEqual(await allowed, {
    behavior: 'allow',
    updatedInput: input,
    decisionClassification: 'user_temporary',
  });

  const denied = query.options.canUseTool('Bash', input, {
    signal: signal(),
    decisionReason: 'Not on the allow list',
  });
  const second = await h.waitFor((frame) => isRequest('permission')(frame) && frame.id === 'r2');
  assert.equal(second.detail, 'Not on the allow list');
  assert.equal(second.title, 'Claude wants to use Bash');
  h.send({ type: 'response', id: 'r2', allow: false });
  assert.deepEqual(await denied, {
    behavior: 'deny',
    message: 'The user declined this in Tandem.',
    decisionClassification: 'user_reject',
  });
});

test('an aborted permission request is cancelled and denied', async () => {
  const h = start();
  const { query } = await h.open();
  const controller = new AbortController();
  const pending = query.options.canUseTool(
    'Bash',
    { command: 'npm install left-pad' },
    { signal: controller.signal },
  );
  const request = await h.waitFor(isRequest('permission'));
  controller.abort();
  const cancelled = await h.waitFor(isEvent('permission_cancelled'));
  assert.deepEqual(cancelled, { type: 'event', event: 'permission_cancelled', id: request.id });
  assert.deepEqual(await pending, {
    behavior: 'deny',
    message: 'The user declined this in Tandem.',
    decisionClassification: 'user_reject',
  });
});

// --- questions -------------------------------------------------------------------------

const LAYOUT = 'Which layout should the page use?';
const CHECKS = 'Which checks should run?';

/** Calls canUseTool for AskUserQuestion and resolves with its result and the question request. */
async function ask(h, query, askSignal = signal()) {
  const pending = query.options.canUseTool('AskUserQuestion', QUESTION_INPUT, {
    signal: askSignal,
  });
  const request = await h.waitFor(isRequest('question'));
  return { pending, request };
}

test('AskUserQuestion becomes a question request in every mode and is allowed with the answers', async () => {
  const answers = { [LAYOUT]: 'Top bar', [CHECKS]: 'Lint' };
  const previews = { [LAYOUT]: QUESTION_INPUT.questions[0].options[1].preview };
  for (const mode of ['ask', 'auto', 'bypass']) {
    const h = start();
    const { query } = await h.open({ permission_mode: mode });
    const { pending, request } = await ask(h, query);
    assert.deepEqual(request.questions, questionRequest(QUESTION_INPUT), mode);
    h.send({ type: 'response', id: request.id, answers, previews });
    assert.deepEqual(
      await pending,
      {
        behavior: 'allow',
        updatedInput: answeredInput(QUESTION_INPUT, { answers, previews }, false),
        decisionClassification: 'user_temporary',
      },
      mode,
    );
    assert.ok(!h.frames.some(isRequest('permission')), mode);
  }
});

test('an aborted question is cancelled and denied', async () => {
  const h = start();
  const { query } = await h.open();
  const controller = new AbortController();
  const { pending, request } = await ask(h, query, controller.signal);
  controller.abort();
  const cancelled = await h.waitFor(isEvent('question_cancelled'));
  assert.deepEqual(cancelled, { type: 'event', event: 'question_cancelled', id: request.id });
  assert.deepEqual(await pending, {
    behavior: 'deny',
    message: 'The user declined this in Tandem.',
    decisionClassification: 'user_reject',
  });
  assert.ok(!h.frames.some(isEvent('permission_cancelled')));
});

test('a dismissal says dismissed when Claude Code lists the capability', async () => {
  const dismiss = async (env) => {
    const h = start(env);
    const { query } = await h.open();
    const id = h.turn('hello');
    await h.waitFor(isEvent('turn_finished', { turn: id }));
    const { pending, request } = await ask(h, query);
    h.send({ type: 'response', id: request.id, answers: {}, dismissed: true });
    return (await pending).updatedInput;
  };

  const listed = await dismiss({ MOCK_CAPABILITIES: 'ask_user_question_unanswered_v1' });
  assert.deepEqual(listed.answers, { [LAYOUT]: '[No preference]', [CHECKS]: '[No preference]' });
  assert.deepEqual(listed.annotations, {
    [LAYOUT]: { unanswered: 'dismissed' },
    [CHECKS]: { unanswered: 'dismissed' },
  });

  const unlisted = await dismiss({});
  assert.deepEqual(unlisted.answers, listed.answers);
  assert.ok(!('annotations' in unlisted));
});

test('every session asks for HTML previews', async () => {
  for (const mode of ['ask', 'auto', 'bypass']) {
    const { query } = await start().open({ permission_mode: mode });
    assert.deepEqual(
      query.options.toolConfig,
      { askUserQuestion: { previewFormat: 'html' } },
      mode,
    );
  }
});

// --- turn settings ---------------------------------------------------------------------

function settingCalls(query) {
  return query.calls.filter(([name]) => name !== 'interrupt');
}

/** Waits until `check()` holds, for up to WAIT_MS. */
async function until(check) {
  const deadline = Date.now() + WAIT_MS;
  while (!check()) {
    if (Date.now() > deadline) {
      throw new Error('timed out');
    }
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

/** Lets queued promise callbacks run (the file's own `settle` waits one turn only). */
async function drain() {
  for (let i = 0; i < 5; i += 1) {
    await new Promise((resolve) => setImmediate(resolve));
  }
}

/** Sends `set_standing` with `policy` and `mode` and resolves with its reply. */
function sendStanding(h, policy, mode) {
  const id = h.send({ type: 'set_standing', policy, permission_mode: mode });
  return h.waitFor(isReply(id));
}

test('turn settings are applied only when they change', async () => {
  const h = start();
  const { query } = await h.open();

  let id = h.turn('hello', 'takeover', { model: 'haiku', effort: 'low' });
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.deepEqual(settingCalls(query), [
    ['setModel', 'haiku'],
    ['applyFlagSettings', { effortLevel: 'low' }],
    ['setPermissionMode', 'acceptEdits'],
  ]);

  query.calls.length = 0;
  id = h.turn('hello', 'guided', { model: 'haiku', effort: 'low' });
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.deepEqual(settingCalls(query), [['setPermissionMode', 'default']]);

  query.calls.length = 0;
  id = h.turn('hello', 'guided', { model: 'default', effort: null });
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.deepEqual(settingCalls(query), [
    ['setModel', undefined],
    ['applyFlagSettings', { effortLevel: null }],
  ]);
});

test('a setting that cannot be applied becomes a notice and the turn still runs', async () => {
  const h = start();
  const { query } = await h.open();
  const original = query.query.setModel;
  query.query.setModel = () => Promise.reject(new Error('unknown model'));
  const id = h.turn('hello', 'discuss', { model: 'nope' });
  await h.waitFor(isEvent('turn_finished', { turn: id, status: 'completed' }));
  const notice = h.frames.find(isEvent('notice'));
  assert.equal(notice.text, 'Could not apply the model: unknown model');
  query.query.setModel = original;
});

// --- permission modes ------------------------------------------------------------------

const POLICY_ORDER = ['discuss', 'guided', 'check', 'takeover', 'agent'];
const DISALLOWED_TOOLS = [
  'EnterPlanMode',
  'ExitPlanMode',
  'EnterWorktree',
  'ExitWorktree',
];

function bashInput(command) {
  return { hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command } };
}

function hookDecision(permissionDecision, permissionDecisionReason) {
  return {
    hookSpecificOutput: {
      hookEventName: 'PreToolUse',
      permissionDecision,
      ...(permissionDecisionReason ? { permissionDecisionReason } : {}),
    },
  };
}

/** Runs each `[policy, extra]` of `turns` in order, waiting until it completes. */
async function finishTurns(h, turns) {
  for (const [policy, extra] of turns) {
    const id = h.turn('hello', policy, extra);
    await h.waitFor(isEvent('turn_finished', { turn: id, status: 'completed' }));
  }
}

test('a session opened in ask or auto cannot bypass permissions', async () => {
  const today = await start().open({ use_my_setup: true });
  for (const overrides of [{}, { permission_mode: 'ask' }, { permission_mode: 'auto' }]) {
    const { query } = await start().open({ use_my_setup: true, ...overrides });
    assert.equal(query.options.permissionMode, 'default');
    const reachable = everything(query.options);
    assert.ok(!reachable.includes('allowDangerouslySkipPermissions'));
    assert.ok(!reachable.includes('bypassPermissions'));
    assert.deepEqual(Object.keys(query.options), Object.keys(today.query.options));
  }
});

test('a session opened in bypass may switch to bypassPermissions', async () => {
  const { query } = await start().open({ permission_mode: 'bypass' });
  assert.equal(query.options.allowDangerouslySkipPermissions, true);
  assert.equal(query.options.permissionMode, 'default');
});

test('every mode keeps plan mode and worktree tools switched off and lets AskUserQuestion through', async () => {
  for (const mode of ['ask', 'auto', 'bypass']) {
    const { query } = await start().open({ permission_mode: mode });
    assert.deepEqual(query.options.disallowedTools, DISALLOWED_TOOLS);
    assert.ok(!query.options.disallowedTools.includes('AskUserQuestion'));
  }
});

test('every chat session runs in Code Mode, new or resumed, in every permission mode', async () => {
  const conversations = [
    ['new', {}],
    ['resumed', { session_id: null, resume: 'earlier-session' }],
  ];
  for (const [kind, conversation] of conversations) {
    for (const mode of [undefined, 'ask', 'auto', 'bypass']) {
      for (const useMySetup of [false, true]) {
        const label = `${kind} session, mode ${mode ?? 'not given'}, use_my_setup ${useMySetup}`;
        const { reply, query } = await start({ PATH: '/usr/bin' }).open({
          ...conversation,
          use_my_setup: useMySetup,
          ...(mode === undefined ? {} : { permission_mode: mode }),
        });
        assert.equal(reply.ok, true, label);
        assert.deepEqual(
          query.options.settings,
          { env: { CLAUDE_CODE_EXPERIMENTAL_CODE_MODE: '1' } },
          label,
        );
        assert.ok(!('CLAUDE_CODE_EXPERIMENTAL_CODE_MODE' in query.options.env), label);
      }
    }
  }
});

test('an unknown permission mode is a bad request', async () => {
  const refused = await start().open({ permission_mode: 'yolo' });
  assert.equal(refused.reply.ok, false);
  assert.equal(refused.reply.error.code, 'bad_request');

  const h = start();
  const { query } = await h.open();
  const id = h.turn('hello', 'discuss', { permission_mode: 'yolo' });
  const reply = await h.waitFor(isReply(id));
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'bad_request');
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(settingCalls(query), []);
  assert.ok(!h.frames.some(isEvent('turn_started')));
});

test('each mode sets its Claude Code permission mode', async () => {
  const everyPolicyIn = (mode) => POLICY_ORDER.map((policy) => [policy, { permission_mode: mode }]);

  const ask = start();
  const askSession = await ask.open({ permission_mode: 'ask' });
  await finishTurns(ask, everyPolicyIn('ask'));
  assert.deepEqual(settingCalls(askSession.query), [['setPermissionMode', 'acceptEdits']]);

  const auto = start();
  const autoSession = await auto.open({ permission_mode: 'ask' });
  await finishTurns(auto, everyPolicyIn('auto'));
  assert.deepEqual(settingCalls(autoSession.query), [['setPermissionMode', 'auto']]);

  const bypass = start();
  const bypassSession = await bypass.open({ permission_mode: 'bypass' });
  await finishTurns(bypass, everyPolicyIn('bypass'));
  assert.deepEqual(settingCalls(bypassSession.query), [
    ['setPermissionMode', 'bypassPermissions'],
  ]);

  const mixed = start();
  const mixedSession = await mixed.open();
  await finishTurns(mixed, [
    ['discuss', { permission_mode: 'auto' }],
    ['takeover', { permission_mode: 'ask' }],
    ['discuss', { permission_mode: 'ask' }],
    ['guided', { permission_mode: 'auto' }],
  ]);
  assert.deepEqual(settingCalls(mixedSession.query), [
    ['setPermissionMode', 'auto'],
    ['setPermissionMode', 'acceptEdits'],
    ['setPermissionMode', 'default'],
    ['setPermissionMode', 'auto'],
  ]);
  for (const h of [ask, auto, bypass, mixed]) {
    assert.ok(!h.frames.some(isEvent('permission_mode_fallback')));
  }
});

test('an agent turn runs in acceptEdits in ask', async () => {
  const h = start();
  const { query } = await h.open();
  const id = h.turn('hello', 'agent');
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.deepEqual(settingCalls(query), [['setPermissionMode', 'acceptEdits']]);
  assert.equal(h.frames.find(isReply(id)).ok, true);
});

test('set_standing changes the rules outside a turn at once', async () => {
  const h = start();
  const { query } = await h.open();
  const hook = hookOf(query);
  const refused = hookDecision('deny', ME_BUILDS_EDIT_MESSAGE);
  assert.deepEqual(await hook(writeInput('a.txt'), 'toolu_1', {}), refused);

  const reply = await sendStanding(h, 'agent', 'ask');
  assert.deepEqual(reply, { type: 'reply', id: reply.id, ok: true, data: {} });
  assert.deepEqual(await hook(writeInput('a.txt'), 'toolu_2', {}), {});

  await sendStanding(h, 'discuss', 'auto');
  assert.deepEqual(await hook(writeInput('a.txt'), 'toolu_3', {}), refused);
  assert.deepEqual(await hook(bashInput('cargo test'), 'toolu_4', {}), hookDecision('allow'));
});

test('a running turn keeps its rules after set_standing, and the new rules apply when it ends', async () => {
  const refused = hookDecision('deny', ME_BUILDS_EDIT_MESSAGE);

  const h = start();
  const { query } = await h.open();
  const hook = hookOf(query);
  const id = await h.holdTurn('discuss');
  await sendStanding(h, 'agent', 'bypass');
  assert.deepEqual(await hook(writeInput('a.txt'), 'toolu_1', {}), refused);
  const pending = query.options.canUseTool(
    'Bash',
    { command: 'npm install left-pad' },
    { signal: signal() },
  );
  const request = await h.waitFor(isRequest('permission'));
  h.send({ type: 'response', id: request.id, allow: false });
  assert.equal((await pending).behavior, 'deny');
  await h.interruptTurn(id);
  assert.deepEqual(await hook(writeInput('a.txt'), 'toolu_2', {}), {});

  const reverse = start();
  const { query: reverseQuery } = await reverse.open({ policy: 'agent' });
  const reverseHook = hookOf(reverseQuery);
  const agent = await reverse.holdTurn('agent');
  await sendStanding(reverse, 'discuss', 'ask');
  assert.deepEqual(await reverseHook(writeInput('a.txt'), 'toolu_1', {}), {});
  await reverse.interruptTurn(agent);
  assert.deepEqual(await reverseHook(writeInput('a.txt'), 'toolu_2', {}), refused);
});

test('Claude Code takes the standing mode only while work runs outside a turn', async () => {
  const h = start();
  const { query } = await h.open();
  await sendStanding(h, 'agent', 'auto');
  await drain();
  assert.deepEqual(settingCalls(query), [], 'no work outside a turn: nothing changes');

  const id = h.turn('jobs', 'discuss');
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  await until(() => settingCalls(query).length >= 1);
  assert.deepEqual(
    settingCalls(query),
    [['setPermissionMode', 'auto']],
    'the turn makes no setting call; the jobs it leaves take the standing mode',
  );

  await sendStanding(h, 'agent', 'ask');
  await until(() => settingCalls(query).length >= 2);
  assert.deepEqual(settingCalls(query).at(-1), ['setPermissionMode', 'acceptEdits']);

  await sendStanding(h, 'discuss', 'ask');
  await until(() => settingCalls(query).length >= 3);
  assert.deepEqual(settingCalls(query).at(-1), ['setPermissionMode', 'default']);

  await sendStanding(h, 'discuss', 'ask');
  await drain();
  assert.equal(settingCalls(query).length, 3, 'the same rules again change nothing');
});

test('a turn Claude Code starts by itself takes the standing mode', async () => {
  const h = start();
  const { query } = await h.open({ policy: 'agent' });
  const from = h.frames.length;
  h.turn('unprompted', 'discuss');
  await h.waitFor(isEvent('unprompted_turn_started'), from);
  await until(() => settingCalls(query).length >= 1);
  assert.deepEqual(settingCalls(query), [['setPermissionMode', 'acceptEdits']]);
  h.send({ type: 'interrupt' });
  await h.waitFor(isEvent('unprompted_turn_finished'), from);
});

test('a standing mode that Claude Code refuses changes nothing', async () => {
  const h = start();
  const { query } = await h.open({ policy: 'agent' });
  const original = query.query.setPermissionMode;
  const tried = [];
  query.query.setPermissionMode = (mode) => {
    tried.push(mode);
    return Promise.reject(new Error('auto mode unavailable for this model'));
  };
  await sendStanding(h, 'agent', 'auto');
  const id = h.turn('jobs', 'discuss');
  const finished = await h.waitFor(isEvent('turn_finished', { turn: id }));
  await until(() => tried.length >= 1);
  await drain();
  query.query.setPermissionMode = original;
  assert.deepEqual(tried, ['auto']);
  const after = h.frames.slice(h.frames.indexOf(finished) + 1);
  assert.ok(!after.some(isEvent('notice')), 'no notice');
  assert.ok(!after.some(isEvent('permission_mode_fallback')), 'no permission_mode_fallback');
  assert.deepEqual(await hookOf(query)(writeInput('a.txt'), 'toolu_1', {}), {});
});

test('set_standing needs an open session, a known policy and a known mode', async () => {
  const h = start();
  const early = await sendStanding(h, 'agent', 'ask');
  assert.equal(early.ok, false);
  assert.deepEqual(early.error, { code: 'no_session', message: 'No Claude session is open.' });

  await h.open();
  const cases = [
    ['yolo', 'ask', 'Unknown policy: yolo'],
    ['agent', 'yolo', 'Unknown permission mode: yolo'],
  ];
  for (const [policy, mode, message] of cases) {
    const reply = await sendStanding(h, policy, mode);
    assert.equal(reply.ok, false, message);
    assert.deepEqual(reply.error, { code: 'bad_request', message }, message);
  }

  const refused = await start().open({ policy: 'yolo' });
  assert.equal(refused.reply.ok, false);
  assert.deepEqual(refused.reply.error, { code: 'bad_request', message: 'Unknown policy: yolo' });
});

test('auto that Claude Code refuses falls back to ask and tells Tandem', async () => {
  const h = start({ MOCK_AUTO: 'unavailable' });
  const { query } = await h.open();
  const from = h.frames.length;
  const id = await h.holdTurn('discuss', { permission_mode: 'auto' });
  assert.deepEqual(h.frames.slice(from), [
    { type: 'reply', id, ok: true, data: {} },
    {
      type: 'event',
      event: 'permission_mode_fallback',
      wanted: 'auto',
      reason: 'Cannot set permission mode to auto: auto mode unavailable for this model',
    },
    { type: 'event', event: 'turn_started', turn: id },
  ]);
  assert.ok(!h.frames.some(isEvent('notice')));

  const hook = hookOf(query);
  assert.deepEqual(await hook(bashInput('cargo test'), 'toolu_1', {}), hookDecision('ask'));
  const pending = query.options.canUseTool(
    'Bash',
    { command: 'npm install left-pad' },
    { signal: signal() },
  );
  const request = await h.waitFor(isRequest('permission'), from);
  assert.equal(request.command, 'npm install left-pad');
  h.send({ type: 'response', id: request.id, allow: false });
  assert.equal((await pending).behavior, 'deny');
  await h.interruptTurn(id);
});

test('bypass in a session that was not opened for it falls back to ask', async () => {
  const h = start();
  const { query } = await h.open();
  const from = h.frames.length;
  const id = await h.holdTurn('guided', { permission_mode: 'bypass' });
  const fallback = h.frames.slice(from).find(isEvent('permission_mode_fallback'));
  assert.equal(fallback.wanted, 'bypass');
  assert.match(fallback.reason, /not launched with --dangerously-skip-permissions/);

  const hook = hookOf(query);
  assert.deepEqual(
    await hook(writeInput('a.txt'), 'toolu_1', {}),
    hookDecision('deny', ME_BUILDS_EDIT_MESSAGE),
  );
  const pending = query.options.canUseTool(
    'Bash',
    { command: 'npm install left-pad' },
    { signal: signal() },
  );
  const request = await h.waitFor(isRequest('permission'), from);
  assert.equal(request.tool, 'Bash');
  h.send({ type: 'response', id: request.id, allow: false });
  assert.equal((await pending).behavior, 'deny');
  await h.interruptTurn(id);
});

/** Every call of the end-to-end matrix, as the SDK would make it. */
function matrixCalls() {
  const inside = path.join(project, 'a.txt');
  const outsideFile = path.join(outside, 'a.txt');
  return [
    { name: 'hook: Bash git status', via: 'hook', tool: 'Bash', input: { command: 'git status' } },
    { name: 'hook: Bash cargo test', via: 'hook', tool: 'Bash', input: { command: 'cargo test' } },
    {
      name: 'hook: Bash npm install',
      via: 'hook',
      tool: 'Bash',
      input: { command: 'npm install left-pad' },
    },
    { name: 'hook: Write inside', via: 'hook', tool: 'Write', input: { file_path: inside } },
    { name: 'hook: Write outside', via: 'hook', tool: 'Write', input: { file_path: outsideFile } },
    {
      name: 'canUseTool: Write inside',
      via: 'canUseTool',
      tool: 'Write',
      input: { file_path: inside },
    },
    {
      name: 'canUseTool: Write outside',
      via: 'canUseTool',
      tool: 'Write',
      input: { file_path: outsideFile },
    },
    {
      name: 'canUseTool: Edit with a blocked path outside',
      via: 'canUseTool',
      tool: 'Edit',
      input: { file_path: inside },
      blockedPath: path.join(outside, 'b.txt'),
    },
    {
      name: 'canUseTool: Bash npm install',
      via: 'canUseTool',
      tool: 'Bash',
      input: { command: 'npm install left-pad' },
    },
    {
      name: 'canUseTool: mcp__brain__search',
      via: 'canUseTool',
      tool: 'mcp__brain__search',
      input: { query: 'x' },
    },
    {
      name: 'hook: mcp__filesystem__write_file inside',
      via: 'hook',
      tool: 'mcp__filesystem__write_file',
      input: { path: inside, content: 'x' },
    },
    {
      name: 'canUseTool: mcp__filesystem__write_file inside',
      via: 'canUseTool',
      tool: 'mcp__filesystem__write_file',
      input: { path: inside, content: 'x' },
    },
  ];
}

/** The hook result for an outcome of the header's hook table under `policy`. */
function expectedHook(outcome, policy) {
  switch (outcome) {
    case 'pass':
      return {};
    case 'refused':
      return hookDecision('deny', editRefusal(policy));
    case 'outside':
      return hookDecision('deny', OUTSIDE_PROJECT_MESSAGE);
    default:
      return hookDecision(outcome);
  }
}

/** The canUseTool result for an outcome under `policy`; a card is answered with deny. */
function expectedCanUseTool(outcome, input, policy) {
  switch (outcome) {
    case 'allow':
      return { behavior: 'allow', updatedInput: input, decisionClassification: 'user_temporary' };
    case 'refused':
      return refusal(editRefusal(policy));
    case 'outside':
      return refusal(OUTSIDE_PROJECT_MESSAGE);
    default:
      return refusal('The user declined this in Tandem.');
  }
}

function refusal(message) {
  return { behavior: 'deny', message, decisionClassification: 'user_reject' };
}

/**
 * Opens a session in `mode` and, in a held turn of each policy, makes every matrix call and
 * compares its result with `expected[name][policy index]`. Returns the harness.
 */
async function checkMatrix(mode, expected) {
  const h = start();
  const { query } = await h.open({ permission_mode: mode });
  const hook = hookOf(query);
  for (const [index, policy] of POLICY_ORDER.entries()) {
    const id = await h.holdTurn(policy, { permission_mode: mode });
    for (const call of matrixCalls()) {
      const outcome = expected[call.name][index];
      const label = `${mode}, ${policy}, ${call.name}`;
      if (call.via === 'hook') {
        const input = {
          hook_event_name: 'PreToolUse',
          tool_name: call.tool,
          tool_input: call.input,
        };
        assert.deepEqual(await hook(input, 'toolu_1', {}), expectedHook(outcome, policy), label);
        continue;
      }
      const from = h.frames.length;
      const pending = query.options.canUseTool(call.tool, call.input, {
        signal: signal(),
        ...(call.blockedPath ? { blockedPath: call.blockedPath } : {}),
      });
      // A card is written as soon as canUseTool is called.
      const card = h.frames.slice(from).find(isRequest('permission'));
      if (outcome === 'card') {
        assert.ok(card, `${label}: no permission request`);
        assert.equal(card.tool, call.tool, label);
        h.send({ type: 'response', id: card.id, allow: false });
      } else {
        assert.equal(card, undefined, `${label}: unexpected permission request`);
      }
      assert.deepEqual(await pending, expectedCanUseTool(outcome, call.input, policy), label);
    }
    await h.interruptTurn(id);
  }
  assert.ok(!h.frames.some(isEvent('permission_mode_fallback')));
  return h;
}

/** The same outcome in every policy of POLICY_ORDER. */
function everyPolicy(outcome) {
  return POLICY_ORDER.map(() => outcome);
}

/** The same outcome in discuss, guided and check, and another in takeover and agent. */
function untilTakeover(outcome, editing) {
  return [outcome, outcome, outcome, editing, editing];
}

test('ask: cards and refusals are as before in every policy', async () => {
  await checkMatrix('ask', {
    'hook: Bash git status': everyPolicy('allow'),
    'hook: Bash cargo test': ['ask', 'ask', 'allow', 'allow', 'allow'],
    'hook: Bash npm install': untilTakeover('ask', 'pass'),
    'hook: Write inside': untilTakeover('refused', 'pass'),
    'hook: Write outside': untilTakeover('refused', 'outside'),
    'canUseTool: Write inside': untilTakeover('refused', 'card'),
    'canUseTool: Write outside': untilTakeover('refused', 'outside'),
    'canUseTool: Edit with a blocked path outside': untilTakeover('refused', 'outside'),
    'canUseTool: Bash npm install': everyPolicy('card'),
    'canUseTool: mcp__brain__search': everyPolicy('card'),
    'hook: mcp__filesystem__write_file inside': untilTakeover('refused', 'pass'),
    'canUseTool: mcp__filesystem__write_file inside': untilTakeover('refused', 'card'),
  });
});

test('auto: Tandem adds no card of its own', async () => {
  await checkMatrix('auto', {
    'hook: Bash git status': everyPolicy('allow'),
    'hook: Bash cargo test': everyPolicy('allow'),
    'hook: Bash npm install': everyPolicy('pass'),
    'hook: Write inside': untilTakeover('refused', 'pass'),
    'hook: Write outside': untilTakeover('refused', 'outside'),
    'canUseTool: Write inside': untilTakeover('refused', 'card'),
    'canUseTool: Write outside': untilTakeover('refused', 'outside'),
    'canUseTool: Edit with a blocked path outside': untilTakeover('refused', 'outside'),
    'canUseTool: Bash npm install': everyPolicy('card'),
    'canUseTool: mcp__brain__search': everyPolicy('card'),
    'hook: mcp__filesystem__write_file inside': untilTakeover('refused', 'pass'),
    'canUseTool: mcp__filesystem__write_file inside': untilTakeover('refused', 'card'),
  });
});

test('bypass: nothing reaches Tandem as a permission request in any policy', async () => {
  const h = await checkMatrix('bypass', {
    'hook: Bash git status': everyPolicy('allow'),
    'hook: Bash cargo test': everyPolicy('allow'),
    'hook: Bash npm install': everyPolicy('pass'),
    'hook: Write inside': everyPolicy('pass'),
    'hook: Write outside': everyPolicy('outside'),
    'canUseTool: Write inside': everyPolicy('allow'),
    'canUseTool: Write outside': everyPolicy('outside'),
    'canUseTool: Edit with a blocked path outside': everyPolicy('outside'),
    'canUseTool: Bash npm install': everyPolicy('allow'),
    'canUseTool: mcp__brain__search': everyPolicy('allow'),
    'hook: mcp__filesystem__write_file inside': everyPolicy('pass'),
    'canUseTool: mcp__filesystem__write_file inside': everyPolicy('allow'),
  });
  assert.deepEqual(h.frames.filter(isRequest('permission')), []);
});

test("outside a turn the hook and canUseTool use the conversation's permission mode, and only Who builds lets Claude edit", async () => {
  const inside = path.join(project, 'a.txt');
  const install = { command: 'npm install left-pad' };
  const allowed = (input) => ({
    behavior: 'allow',
    updatedInput: input,
    decisionClassification: 'user_temporary',
  });

  // Me builds (no policy given, so discuss) in bypass: no edits, and Bash runs without a card.
  const meBuilds = start();
  const { query: meQuery } = await meBuilds.open({ permission_mode: 'bypass' });
  assert.deepEqual(
    await hookOf(meQuery)(writeInput('a.txt'), 'toolu_1', {}),
    hookDecision('deny', ME_BUILDS_EDIT_MESSAGE),
  );
  assert.deepEqual(
    await meQuery.options.canUseTool('Write', { file_path: inside }, { signal: signal() }),
    refusal(ME_BUILDS_EDIT_MESSAGE),
  );
  assert.deepEqual(
    await meQuery.options.canUseTool('Bash', install, { signal: signal() }),
    allowed(install),
  );
  assert.ok(!meBuilds.frames.some(isRequest('permission')), 'bypass shows no card');

  // Claude builds in bypass: edits inside the project run without a card.
  const claudeBuilds = start();
  const { query: claudeQuery } = await claudeBuilds.open({
    permission_mode: 'bypass',
    policy: 'agent',
  });
  const claudeHook = hookOf(claudeQuery);
  assert.deepEqual(await claudeHook(writeInput('a.txt'), 'toolu_1', {}), {});
  assert.deepEqual(
    await claudeHook(writeInput(path.join(outside, 'a.txt')), 'toolu_2', {}),
    hookDecision('deny', OUTSIDE_PROJECT_MESSAGE),
  );
  assert.deepEqual(
    await claudeQuery.options.canUseTool('Write', { file_path: inside }, { signal: signal() }),
    allowed({ file_path: inside }),
  );
  assert.ok(!claudeBuilds.frames.some(isRequest('permission')), 'bypass shows no card');

  // Claude builds in ask: builds are allowed, and what Claude Code asks about shows a card.
  const ask = start();
  const { query: askQuery } = await ask.open({ permission_mode: 'ask', policy: 'agent' });
  assert.deepEqual(
    await hookOf(askQuery)(bashInput('cargo test'), 'toolu_1', {}),
    hookDecision('allow'),
  );
  const pending = askQuery.options.canUseTool('Bash', install, { signal: signal() });
  const request = await ask.waitFor(isRequest('permission'));
  assert.equal(request.command, 'npm install left-pad');
  ask.send({ type: 'response', id: request.id, allow: false });
  assert.equal((await pending).behavior, 'deny');

  // Me builds in auto: Tandem adds no card of its own.
  const auto = start();
  const { query: autoQuery } = await auto.open({ permission_mode: 'auto' });
  const autoHook = hookOf(autoQuery);
  assert.deepEqual(await autoHook(bashInput('cargo test'), 'toolu_1', {}), hookDecision('allow'));
  assert.deepEqual(await autoHook(bashInput('npm install left-pad'), 'toolu_2', {}), {});
});

// --- events ----------------------------------------------------------------------------

test('the plan scenario produces its events in order after the turn reply', async () => {
  const h = start();
  await h.open();
  const from = h.frames.length;
  const id = h.turn('plan');
  const request = await h.waitFor(isRequest('tool'));
  assert.deepEqual(request, {
    type: 'request',
    id: 'r1',
    request: 'tool',
    name: 'propose_plan',
    input: {
      goal: 'g',
      done_when: ['d'],
      steps: [{ kind: 'edit_file', target: 'src/cli.rs', summary: 's', language: 'rust' }],
    },
  });
  h.send({ type: 'response', id: 'r1', ok: true, text: 'shown' });
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.deepEqual(h.frames.slice(from), [
    { type: 'reply', id, ok: true, data: {} },
    { type: 'event', event: 'turn_started', turn: id },
    { type: 'event', event: 'text_delta', text: 'Here' },
    {
      type: 'event',
      event: 'activity',
      kind: 'read',
      label: 'src/cli.rs',
      id: 'toolu_1',
      tool: 'Read',
      parent: null,
      detail: { type: 'read', path: 'src/cli.rs', offset: null, limit: null },
    },
    request,
    { type: 'event', event: 'assistant_text', text: 'Here is the plan.' },
    { type: 'event', event: 'turn_finished', turn: id, status: 'completed', error: null },
  ]);
});

test('a change to the slash commands becomes a commands event before the turn finishes', async () => {
  const h = start();
  await h.open();
  const from = h.frames.length;
  const id = h.turn('commands');
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  const frames = h.frames.slice(from);
  const commands = frames.findIndex(isEvent('commands'));
  assert.deepEqual(frames[commands], {
    type: 'event',
    event: 'commands',
    commands: [{ name: 'deploy', description: 'Deploy', argument_hint: '<env>', aliases: [] }],
  });
  assert.ok(commands < frames.findIndex(isEvent('turn_finished', { turn: id })));
});

test('a rate-limited turn finishes with the friendly text', async () => {
  const h = start();
  await h.open();
  const id = h.turn('limit');
  const finished = await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.equal(finished.status, 'error');
  assert.equal(finished.error, RATE_LIMIT_TEXT);
});

test('an interrupted turn finishes as interrupted', async () => {
  const h = start();
  await h.open();
  const id = await h.holdTurn('takeover');
  const finished = await h.interruptTurn(id);
  assert.equal(finished.status, 'interrupted');
  assert.equal(finished.error, null);
});

test('a turn stopped while its settings are applied finishes as interrupted without reaching Claude', async () => {
  const h = start();
  const { query } = await h.open();
  const original = query.query.setPermissionMode;
  const modeRequested = new Promise((requested) => {
    query.query.setPermissionMode = () =>
      new Promise((applied) => {
        requested(applied);
      });
  });
  const from = h.frames.length;
  const id = h.turn('hello', 'takeover');
  const applyMode = await modeRequested;
  const stop = h.send({ type: 'interrupt' });
  applyMode();
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  query.query.setPermissionMode = original;
  assert.deepEqual(h.frames.slice(from), [
    { type: 'reply', id, ok: true, data: {} },
    { type: 'reply', id: stop, ok: true, data: {} },
    { type: 'event', event: 'turn_started', turn: id },
    { type: 'event', event: 'turn_finished', turn: id, status: 'interrupted', error: null },
  ]);
  assert.deepEqual(query.prompts, []);

  const next = h.turn('hello');
  const finished = await h.waitFor(isEvent('turn_finished', { turn: next }));
  assert.equal(finished.status, 'completed');
});

test('a second turn while one runs replies busy', async () => {
  const h = start();
  await h.open();
  const id = await h.holdTurn('discuss');
  const second = h.turn('hello');
  const reply = await h.waitFor(isReply(second));
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'busy');
  await h.interruptTurn(id);
});

test('a turn before open_session replies no_session', async () => {
  const h = start();
  const id = h.turn('hello');
  const reply = await h.waitFor(isReply(id));
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'no_session');
});

test('a turn with an unknown policy or empty text is a bad request', async () => {
  const h = start();
  await h.open();
  for (const id of [
    h.turn('hello', 'yolo'),
    h.turn('', 'discuss'),
    h.turn('', 'discuss', { attachments: [] }),
  ]) {
    const reply = await h.waitFor(isReply(id));
    assert.equal(reply.error.code, 'bad_request');
  }
});

test('a turn with an attached file gives Claude the file blocks, then its text', async () => {
  const h = start();
  const { query } = await h.open();
  const file = path.join(outside, 'notes.txt');
  fs.writeFileSync(file, 'remember this');
  const id = h.turn('Read my notes', 'discuss', { attachments: [file] });
  const finished = await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.equal(finished.status, 'completed');
  assert.deepEqual(query.prompts[0].message.content, [
    { type: 'text', text: `<file path="${file}">\nremember this\n</file>` },
    { type: 'text', text: 'Read my notes' },
  ]);
});

test('a turn with files and no text gives Claude only the file blocks', async () => {
  const h = start();
  const { query } = await h.open();
  const file = path.join(outside, 'alone.txt');
  fs.writeFileSync(file, 'just this');
  const id = h.turn('', 'discuss', { attachments: [file] });
  assert.equal((await h.waitFor(isReply(id))).ok, true);
  const finished = await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.equal(finished.status, 'completed');
  assert.deepEqual(query.prompts[0].message.content, [
    { type: 'text', text: `<file path="${file}">\njust this\n</file>` },
  ]);
});

test('a turn with a file that cannot be attached is refused and never reaches Claude', async () => {
  const h = start();
  const { query } = await h.open();
  const from = h.frames.length;
  const id = h.turn('Read my notes', 'discuss', { attachments: [path.join(outside, 'gone.txt')] });
  const reply = await h.waitFor(isReply(id));
  assert.deepEqual(reply, {
    type: 'reply',
    id,
    ok: false,
    error: { code: 'attachment', message: 'Could not attach gone.txt: it cannot be read.' },
  });
  await new Promise((resolve) => setImmediate(resolve));
  assert.ok(!h.frames.slice(from).some(isEvent('turn_started')));
  assert.deepEqual(query.prompts, []);

  const next = h.turn('hello');
  const finished = await h.waitFor(isEvent('turn_finished', { turn: next }));
  assert.equal(finished.status, 'completed');
});

test('Claude Code stopping during a turn finishes the turn and closes the session', async () => {
  const h = start();
  const { query } = await h.open();
  const id = await h.holdTurn('discuss');
  query.query.close();
  const finished = await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.equal(finished.status, 'error');
  const closed = await h.waitFor(isEvent('session_closed'));
  assert.equal(typeof closed.reason, 'string');
});

test('close_session closes the query without a session_closed event', async () => {
  const h = start();
  const { query } = await h.open();
  const id = h.send({ type: 'close_session' });
  assert.deepEqual(await h.waitFor(isReply(id)), { type: 'reply', id, ok: true, data: {} });
  const next = h.turn('hello');
  assert.equal((await h.waitFor(isReply(next))).error.code, 'no_session');
  await new Promise((resolve) => setImmediate(resolve));
  assert.ok(!h.frames.some(isEvent('session_closed')));
  assert.deepEqual(query.prompts, []);
});

// --- steering a running turn -----------------------------------------------------------

function steer(h, text, extra = {}) {
  return h.send({ type: 'steer', text, ...extra });
}

/** Lets pending promise callbacks run, such as the end of a fetch whose figures just came. */
const settle = () => new Promise((resolve) => setImmediate(resolve));

test("a turn's prompt carries a uuid", async () => {
  const h = start();
  const { query } = await h.open();
  const id = h.turn('hello');
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.equal(typeof query.prompts[0].uuid, 'string');
  assert.notEqual(query.prompts[0].uuid, '');
});

test('a steer without a running turn replies no_turn', async () => {
  const h = start();
  await h.open();
  const id = steer(h, 'also check the README');
  assert.deepEqual(await h.waitFor(isReply(id)), {
    type: 'reply',
    id,
    ok: false,
    error: { code: 'no_turn', message: 'Claude is not working on a turn that can take a message.' },
  });
});

test('a steer needs an open session and a text or a file', async () => {
  const h = start();
  const early = steer(h, 'also');
  assert.equal((await h.waitFor(isReply(early))).error.code, 'no_session');
  await h.open();
  const id = await h.holdTurn('discuss');
  const file = path.join(outside, 'steer-only.txt');
  fs.writeFileSync(file, 'only this');
  const missing = h.send({ type: 'steer' });
  const empty = steer(h, '');
  const filesOnly = steer(h, '', { attachments: [file] });
  assert.equal((await h.waitFor(isReply(missing))).error.code, 'bad_request');
  assert.equal((await h.waitFor(isReply(empty))).error.code, 'bad_request');
  assert.equal((await h.waitFor(isReply(filesOnly))).ok, true);
  await h.interruptTurn(id);
});

test('a steer Claude folds into its turn ends the turn once, after the answer', async () => {
  const h = start();
  const { query } = await h.open();
  const from = h.frames.length;
  const id = h.turn('steer_fold');
  await h.waitFor(isEvent('turn_started', { turn: id }));
  const steered = steer(h, 'also');
  assert.deepEqual(await h.waitFor(isReply(steered)), {
    type: 'reply',
    id: steered,
    ok: true,
    data: {},
  });
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  await settle();
  const [first, second] = query.prompts;
  assert.equal(second.priority, 'next');
  assert.equal(typeof second.uuid, 'string');
  assert.notEqual(second.uuid, first.uuid);
  assert.deepEqual(events(h, from).slice(-2), [
    { type: 'event', event: 'assistant_text', text: 'folded also' },
    { type: 'event', event: 'turn_finished', turn: id, status: 'completed', error: null },
  ]);
  assert.equal(eventsNamed(h, 'turn_finished', from).length, 1);
});

test('a steer Claude reads after a result keeps the turn open until its own result', async () => {
  const h = start();
  await h.open();
  const from = h.frames.length;
  const id = h.turn('steer_late');
  await h.waitFor(isEvent('turn_started', { turn: id }));
  const steered = steer(h, 'more');
  assert.equal((await h.waitFor(isReply(steered))).ok, true);
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  await settle();
  const story = events(h, from)
    .filter((frame) => frame.event === 'assistant_text' || frame.event === 'turn_finished')
    .map((frame) => (frame.event === 'assistant_text' ? frame.text : `finished ${frame.status}`));
  assert.deepEqual(story, ['first', 'then more', 'finished completed']);
});

test('Stop with an unread steer cancels it and says Claude never read it', async () => {
  const h = start();
  const { query } = await h.open();
  const id = await h.holdTurn('discuss');
  const steered = steer(h, 'also');
  assert.equal((await h.waitFor(isReply(steered))).ok, true);
  const from = h.frames.length;
  const finished = await h.interruptTurn(id);
  assert.equal(finished.status, 'interrupted');
  const notice = await h.waitFor(isEvent('notice'), from);
  assert.equal(notice.text, 'Claude stopped before reading your last message.');
  assert.ok(h.frames.indexOf(finished) < h.frames.indexOf(notice));
  assert.deepEqual(
    query.calls.filter(([name]) => name === 'interrupt'),
    [['interrupt', { cancelQueued: true }]],
  );

  const next = h.turn('hello');
  const after = await h.waitFor(isEvent('turn_finished', { turn: next }));
  assert.equal(after.status, 'completed');
  assert.deepEqual(query.cancelled.map((prompt) => prompt.message.content), ['also']);
});

test('Stop between results ends the turn although no further result comes', async () => {
  const h = start();
  await h.open();
  const id = h.turn('steer_between');
  await h.waitFor(isEvent('turn_started', { turn: id }));
  const steered = steer(h, 'also');
  assert.equal((await h.waitFor(isReply(steered))).ok, true);
  // The first result has come: it says a steered message is still to be read.
  await settle();
  assert.ok(!h.frames.some(isEvent('turn_finished', { turn: id })));
  const from = h.frames.length;
  const finished = await h.interruptTurn(id);
  assert.equal(finished.status, 'interrupted');
  const notice = await h.waitFor(isEvent('notice'), from);
  assert.equal(notice.text, 'Claude stopped before reading your last message.');
});

test('Stop after Claude went on with a steer waits for the result and has no notice', async () => {
  const h = start();
  await h.open();
  const id = h.turn('steer_then_hold');
  await h.waitFor(isEvent('turn_started', { turn: id }));
  const from = h.frames.length;
  const steered = steer(h, 'more');
  assert.equal((await h.waitFor(isReply(steered))).ok, true);
  await h.waitFor(isEvent('assistant_text', { text: 'then more' }), from);
  const finished = await h.interruptTurn(id);
  assert.equal(finished.status, 'interrupted');
  await settle();
  assert.equal(eventsNamed(h, 'turn_finished', from).length, 1);
  assert.ok(!h.frames.slice(from).some(isEvent('notice')));
});

test('Stop without a steer interrupts without cancelling queued messages', async () => {
  const h = start();
  const { query } = await h.open();
  const id = await h.holdTurn('discuss');
  const from = h.frames.length;
  await h.interruptTurn(id);
  await settle();
  assert.deepEqual(
    query.calls.filter(([name]) => name === 'interrupt'),
    [['interrupt', undefined]],
  );
  assert.ok(!h.frames.slice(from).some(isEvent('notice')));
});

test('a steer with an attached file gives Claude the file blocks, then its text', async () => {
  const h = start();
  const { query } = await h.open();
  const file = path.join(outside, 'steer.txt');
  fs.writeFileSync(file, 'look here');
  const id = h.turn('steer_fold');
  await h.waitFor(isEvent('turn_started', { turn: id }));
  const steered = steer(h, 'see this', { attachments: [file] });
  assert.equal((await h.waitFor(isReply(steered))).ok, true);
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  assert.deepEqual(query.prompts[1].message.content, [
    { type: 'text', text: `<file path="${file}">\nlook here\n</file>` },
    { type: 'text', text: 'see this' },
  ]);
  assert.ok(h.frames.some(isEvent('assistant_text', { text: 'folded see this' })));
});

test('consumedUuids reads which user messages a result consumed', () => {
  assert.deepEqual(consumedUuids({ user_message_uuids: ['a', 1, 'b'] }), ['a', 'b']);
  assert.deepEqual(consumedUuids({ user_message_uuid: 'a' }), ['a']);
  assert.equal(consumedUuids({ type: 'result' }), null);
  assert.equal(consumedUuids(undefined), null);
});

test('turnContinues waits only for a steered message Claude Code has not consumed', () => {
  assert.equal(turnContinues({ user_message_uuids: ['t', 's'] }, new Set(), ['t', 's']), false);
  assert.equal(turnContinues({ user_message_uuids: ['t'] }, new Set(['s']), ['t']), true);
  assert.equal(turnContinues({ queued_turn_count: 1 }, new Set(['s']), null), true);
  assert.equal(turnContinues({}, new Set(['s']), null), false);
  assert.equal(
    turnContinues({ user_message_uuids: ['t'], queued_turn_count: 0 }, new Set(['s']), ['t']),
    true,
  );
});

test('unreadNotice counts the messages Claude never read', () => {
  assert.equal(unreadNotice(1), 'Claude stopped before reading your last message.');
  assert.equal(unreadNotice(3), 'Claude stopped before reading your last 3 messages.');
});

// --- tool calls, progress and usage -----------------------------------------------------

function events(h, from = 0) {
  return h.frames.slice(from).filter((frame) => frame.type === 'event');
}

function eventsNamed(h, name, from = 0) {
  return events(h, from).filter((frame) => frame.event === name);
}

/** Runs the `tools` scenario and resolves with the frames it produced and the time span. */
async function runTools(h) {
  const from = h.frames.length;
  const before = Date.now();
  const id = h.turn('tools');
  await h.waitFor(isEvent('turn_finished', { turn: id }), from);
  return { from, id, before, after: Date.now() };
}

/** How many times the plan's usage was asked for in the query. */
function fetches(query) {
  return query.calls.filter(([name]) => name === 'usage').length;
}

/** Matches a `limits` event whose 5-hour window is at `pct`. */
function limitsAt(pct) {
  return (frame) => isEvent('limits')(frame) && frame.five_hour?.pct === pct;
}

/** Mocks `setTimeout` and `Date` from noon on 1 December 2026; `setImmediate` stays real. */
function mockClock(t) {
  t.mock.timers.enable({ apis: ['setTimeout', 'Date'], now: Date.parse('2026-12-01T12:00:00Z') });
}

test('tool calls carry their id, tool, parent and detail', async () => {
  const h = start();
  await h.open();
  const { from } = await runTools(h);
  assert.deepEqual(eventsNamed(h, 'activity', from), [
    {
      type: 'event',
      event: 'activity',
      kind: 'command',
      label: 'cargo test',
      id: 'toolu_b',
      tool: 'Bash',
      parent: null,
      detail: { type: 'bash', command: 'cargo test', description: 'Run tests' },
    },
    {
      type: 'event',
      event: 'activity',
      kind: 'tool',
      label: 'Agent',
      id: 'toolu_a',
      tool: 'Agent',
      parent: null,
      detail: { type: 'agent', description: 'Find callers', subagent_type: 'explorer' },
    },
    {
      type: 'event',
      event: 'activity',
      kind: 'read',
      label: 'src/cli.rs',
      id: 'toolu_r',
      tool: 'Read',
      parent: 'toolu_a',
      detail: { type: 'read', path: 'src/cli.rs', offset: 1, limit: 20 },
    },
  ]);
});

test('results come back for shown tool calls only', async () => {
  const h = start();
  await h.open();
  const { from } = await runTools(h);
  assert.deepEqual(eventsNamed(h, 'tool_result', from), [
    {
      type: 'event',
      event: 'tool_result',
      id: 'toolu_r',
      output: 'fn main() {}',
      is_error: false,
      truncated: false,
    },
    {
      type: 'event',
      event: 'tool_result',
      id: 'toolu_b',
      output: 'test result: FAILED',
      is_error: true,
      truncated: false,
    },
    {
      type: 'event',
      event: 'tool_result',
      id: 'toolu_a',
      output: 'Found 2 callers',
      is_error: false,
      truncated: false,
    },
  ]);
});

test('progress follows the main conversation and changes only when it differs', async () => {
  const h = start();
  await h.open();
  const { from } = await runTools(h);
  const progress = eventsNamed(h, 'progress', from).map(({ state, tool }) => [state, tool]);
  assert.deepEqual(progress, [
    ['working', null],
    ['thinking', null],
    ['tool', 'Bash'],
    ['tool', 'Agent'],
    ['tool', null],
    ['compacting', null],
    ['working', null],
    ['responding', null],
  ]);
  const finished = h.frames.findIndex(isEvent('turn_finished'));
  assert.ok(
    h.frames.slice(finished).every((frame) => frame.event !== 'progress'),
    'no progress after the turn',
  );
});

test('the session model is reported from init once', async () => {
  const h = start();
  await h.open();
  const first = await runTools(h);
  assert.deepEqual(eventsNamed(h, 'session_info', first.from), [
    { type: 'event', event: 'session_info', model: TOOLS_MODEL },
  ]);
  const second = await runTools(h);
  assert.deepEqual(eventsNamed(h, 'session_info', second.from), []);
});

test('the prompt cache is reported once per main response from its request time', async () => {
  const h = start();
  await h.open();
  const { from, before, after } = await runTools(h);
  const cache = eventsNamed(h, 'cache', from);
  assert.equal(cache.length, 2, JSON.stringify(cache));
  for (const event of cache) {
    assert.equal(event.ttl, '1h');
    assert.ok(event.at_ms >= before && event.at_ms <= after, JSON.stringify(event));
  }
});

test('a rate limit event updates the plan limits', async () => {
  const h = start();
  await h.open();
  const { from } = await runTools(h);
  assert.deepEqual(eventsNamed(h, 'limits', from), [
    {
      type: 'event',
      event: 'limits',
      five_hour: { pct: 42, resets_at: 1_763_480_000 },
      seven_day: null,
      scoped: [],
      source: 'rate_limit_event',
    },
  ]);
});

test('without getContextUsage the context comes from the last main response', async () => {
  const h = start();
  await h.open();
  const { from } = await runTools(h);
  const finished = h.frames.findIndex(isEvent('turn_finished'));
  const context = eventsNamed(h, 'usage_context', from);
  assert.deepEqual(context, [
    {
      type: 'event',
      event: 'usage_context',
      used: 5345,
      max: 200_000,
      percent: 2.7,
      model: TOOLS_MODEL,
    },
  ]);
  assert.ok(h.frames.indexOf(context[0]) > finished, 'reported once the window is known');
});

/** The categories of the mock's context answer as the `usage_context` event carries them. */
const MOCK_CATEGORIES = [
  { id: 'system_prompt', name: 'System prompt', tokens: 3_100, kind: 'used' },
  { id: 'system_tools', name: 'System tools', tokens: 14_200, kind: 'used' },
  { id: 'mcp_tools', name: 'MCP tools', tokens: 1_300, kind: 'used' },
  { id: 'memory_files', name: 'Memory files', tokens: 2_400, kind: 'used' },
  { id: 'skills', name: 'Skills', tokens: 900, kind: 'used' },
  { id: 'messages', name: 'Messages', tokens: 62_310, kind: 'used' },
  { id: 'autocompact_buffer', name: 'Autocompact buffer', tokens: 33_000, kind: 'buffer' },
  { id: 'free_space', name: 'Free space', tokens: 82_790, kind: 'free' },
];

test('the context size is asked for after open and after each turn, the plan usage after open', async () => {
  const h = start({ MOCK_USAGE: 'ok' });
  const { query } = await h.open();
  const context = await h.waitFor(isEvent('usage_context'));
  assert.deepEqual(context, {
    type: 'event',
    event: 'usage_context',
    used: 84_210,
    max: 200_000,
    percent: 42.1,
    model: TOOLS_MODEL,
    categories: MOCK_CATEGORIES,
    auto_compact_at: 167_000,
  });
  const limits = await h.waitFor(isEvent('limits'));
  assert.deepEqual(limits, {
    type: 'event',
    event: 'limits',
    five_hour: { pct: 37, resets_at: Date.parse('2026-11-18T15:40:00Z') / 1000 },
    seven_day: { pct: 12, resets_at: Date.parse('2026-11-23T09:00:00Z') / 1000 },
    scoped: [{ name: 'Fable', pct: 64, resets_at: Date.parse('2026-11-23T09:00:00Z') / 1000 }],
    source: 'usage',
  });
  assert.deepEqual(
    query.calls.filter(([name]) => name === 'getContextUsage' || name === 'usage'),
    [
      ['getContextUsage', { detail: 'summary' }],
      ['usage', { skipBehaviors: true }],
    ],
  );

  const { from } = await runTools(h);
  await h.waitFor(
    (frame) => isEvent('usage_context')(frame) && frame.used === 84_210,
    h.frames.findIndex(isEvent('turn_finished')),
  );
  const live = eventsNamed(h, 'usage_context', from);
  assert.deepEqual(
    live.map(({ used, max, percent }) => [used, max, percent]),
    [
      [5030, 200_000, 2.5],
      [5345, 200_000, 2.7],
      [84_210, 200_000, 42.1],
    ],
    'live estimates while the turn runs, then the answer after it',
  );
  assert.ok(!('categories' in live[0]), 'a live figure has no categories');
  assert.ok(!('categories' in live[1]), 'a live figure has no categories');
  assert.deepEqual(live[2].categories, MOCK_CATEGORIES, 'the answer says what fills the window');
  assert.deepEqual(
    query.calls.filter(([name]) => name === 'getContextUsage' || name === 'usage'),
    [
      ['getContextUsage', { detail: 'summary' }],
      ['usage', { skipBehaviors: true }],
      ['getContextUsage', { detail: 'summary' }],
    ],
    'the plan usage is not asked for after a turn',
  );
});

test('a context answer with new categories goes out even when its size is the same', async () => {
  const h = start({ MOCK_USAGE: 'ok' });
  const { query } = await h.open();
  await h.waitFor(isEvent('usage_context'));
  const tokens = { memory_files: 3_400, messages: 61_310 };
  const moved = {
    ...mockSdk.CONTEXT_USAGE,
    categories: mockSdk.CONTEXT_USAGE.categories.map((row) => ({
      ...row,
      tokens: tokens[row.id] ?? row.tokens,
    })),
  };
  let asks = 0;
  query.query.getContextUsage = async () => {
    asks += 1;
    return moved;
  };

  const first = h.turn('hello');
  await h.waitFor(isEvent('turn_finished', { turn: first }));
  const update = await h.waitFor(
    (frame) =>
      isEvent('usage_context')(frame) &&
      frame.categories?.find(({ id }) => id === 'memory_files')?.tokens === 3_400,
  );
  assert.equal(update.used, 84_210);

  const second = h.turn('hello');
  await h.waitFor(isEvent('turn_finished', { turn: second }));
  await settle();
  assert.equal(asks, 2);
  assert.equal(eventsNamed(h, 'usage_context').length, 2, 'the same answer again is not sent');
});

test('a context answer without categories sends the size alone', async () => {
  const h = start({ MOCK_USAGE: 'ok' });
  const { query } = await h.open();
  query.query.getContextUsage = async () => ({
    ...mockSdk.CONTEXT_USAGE,
    categories: [],
    autoCompactThreshold: undefined,
  });
  assert.deepEqual(await h.waitFor(isEvent('usage_context')), {
    type: 'event',
    event: 'usage_context',
    used: 84_210,
    max: 200_000,
    percent: 42.1,
    model: TOOLS_MODEL,
  });
});

test('the synthetic message of an API error leaves the context and cache alone', async () => {
  const h = start();
  await h.open();
  const from = h.frames.length;
  const id = h.turn('api_error');
  const finished = await h.waitFor(isEvent('turn_finished', { turn: id }), from);
  assert.equal(finished.error, RATE_LIMIT_TEXT);
  assert.deepEqual(
    eventsNamed(h, 'cache', from).map(({ ttl }) => ttl),
    ['1h'],
    'only the real response reports the cache',
  );
  assert.deepEqual(
    eventsNamed(h, 'usage_context', from).map(({ used, model }) => [used, model]),
    [[5345, TOOLS_MODEL]],
  );
});

test('a real response with an error still counts for the context and cache', async () => {
  const h = start();
  await h.open();
  const from = h.frames.length;
  const id = h.turn('cut_off');
  await h.waitFor(isEvent('turn_finished', { turn: id }), from);
  assert.deepEqual(
    eventsNamed(h, 'cache', from).map(({ ttl }) => ttl),
    ['1h'],
  );
  assert.deepEqual(
    eventsNamed(h, 'usage_context', from).map(({ used, model }) => [used, model]),
    [[5345, TOOLS_MODEL]],
  );
});

test('an empty context before any main response is no data', async () => {
  const h = start({ MOCK_USAGE: 'ok' });
  const { query } = await h.open();
  let asks = 0;
  // Claude Code counts nothing in a session that has not called the model yet.
  const empty = { ...mockSdk.CONTEXT_USAGE, totalTokens: 0, percentage: 0 };
  query.query.getContextUsage = async () => (asks++ === 0 ? empty : mockSdk.CONTEXT_USAGE);
  await h.waitFor(isEvent('limits'));
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(asks, 1);
  assert.deepEqual(eventsNamed(h, 'usage_context'), []);

  const { from } = await runTools(h);
  await h.waitFor((frame) => isEvent('usage_context')(frame) && frame.used === 84_210, from);
  assert.deepEqual(
    eventsNamed(h, 'usage_context', from).map(({ used, max }) => [used, max]),
    [
      [5030, 200_000],
      [5345, 200_000],
      [84_210, 200_000],
    ],
    'the window it named lets the first responses show live',
  );
});

test('a context answer never replaces a newer figure', async () => {
  const h = start({ MOCK_USAGE: 'ok' });
  const { query } = await h.open();
  const answers = [];
  query.query.getContextUsage = () => new Promise((resolve) => answers.push(resolve));
  await h.waitFor(isEvent('limits'));
  const context = (used) => ({ ...mockSdk.CONTEXT_USAGE, totalTokens: used });
  answers[0](context(20_000));
  await h.waitFor((frame) => isEvent('usage_context')(frame) && frame.used === 20_000);

  // Asked after this turn, answered only after the next turn's responses came in.
  const hello = h.turn('hello');
  await h.waitFor(isEvent('turn_finished', { turn: hello }));
  const { from } = await runTools(h);
  assert.equal(answers.length, 3);
  answers[1](context(1_000));
  await new Promise((resolve) => setImmediate(resolve));
  answers[2](context(84_210));
  await h.waitFor((frame) => isEvent('usage_context')(frame) && frame.used === 84_210, from);
  assert.deepEqual(
    eventsNamed(h, 'usage_context').map(({ used }) => used),
    [20_000, 5030, 5345, 84_210],
  );
});

test('usage calls that fail or throw never break the session or a turn', async () => {
  for (const mode of ['fail', 'throw']) {
    const h = start({ MOCK_USAGE: mode });
    const { reply, query } = await h.open();
    assert.equal(reply.ok, true);
    const id = h.turn('hello');
    const finished = await h.waitFor(isEvent('turn_finished', { turn: id }));
    assert.equal(finished.status, 'completed');
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepEqual(eventsNamed(h, 'usage_context'), [], mode);
    assert.deepEqual(eventsNamed(h, 'limits'), [], mode);
    assert.ok(query.calls.some(([name]) => name === 'getContextUsage'), mode);
  }
});

test('a session that closed reports no late usage', async () => {
  const h = start({ MOCK_USAGE: 'ok' });
  const { query } = await h.open();
  await h.waitFor(isEvent('limits'));
  let answer;
  query.query.getContextUsage = () =>
    new Promise((resolve) => {
      answer = resolve;
    });
  const id = h.turn('hello');
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  const closed = h.send({ type: 'close_session' });
  await h.waitFor(isReply(closed));
  const from = h.frames.length;
  answer({ totalTokens: 1, maxTokens: 2, model: 'm' });
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(events(h, from), []);
});

test('the plan usage is fetched when the session opens and every 60 s after', async (t) => {
  mockClock(t);
  const h = start({ MOCK_USAGE: 'live' });
  const { query } = await h.open();
  await h.waitFor(limitsAt(10));
  await settle();
  t.mock.timers.tick(59_999);
  await settle();
  assert.equal(fetches(query), 1);
  t.mock.timers.tick(1);
  await h.waitFor(limitsAt(20));
  await settle();
  t.mock.timers.tick(60_000);
  await h.waitFor(limitsAt(30));
  assert.equal(fetches(query), 3);
});

test('refresh_usage replies at once and fetches unless the last fetch started under 10 s ago', async (t) => {
  mockClock(t);
  const h = start({ MOCK_USAGE: 'live' });
  const { query } = await h.open();
  await h.waitFor(limitsAt(10));
  const early = h.send({ type: 'refresh_usage' });
  assert.deepEqual(h.frames.find(isReply(early)), { type: 'reply', id: early, ok: true, data: {} });
  await settle();
  assert.equal(fetches(query), 1, 'the last fetch started just now');

  t.mock.timers.tick(10_000);
  const later = h.send({ type: 'refresh_usage' });
  assert.deepEqual(h.frames.find(isReply(later)), { type: 'reply', id: later, ok: true, data: {} });
  await h.waitFor(limitsAt(20));
  await settle();

  t.mock.timers.tick(59_999);
  await settle();
  assert.equal(fetches(query), 2, 'the next timed fetch comes 60 s after the asked one');
  t.mock.timers.tick(1);
  await h.waitFor(limitsAt(30));
});

test('only one plan usage fetch runs at a time, and one that hangs for 30 s stops holding back the next', async (t) => {
  mockClock(t);
  const h = start({ MOCK_USAGE: 'live' });
  const { query } = await h.open();
  await h.waitFor(limitsAt(10));
  await settle();
  query.query.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET = (opts) => {
    query.calls.push(['usage', opts]);
    return new Promise(() => {});
  };
  t.mock.timers.tick(60_000);
  await settle();
  assert.equal(fetches(query), 2);

  t.mock.timers.tick(15_000);
  h.send({ type: 'refresh_usage' });
  await settle();
  assert.equal(fetches(query), 2, 'the hanging fetch still holds back the next');

  t.mock.timers.tick(15_000);
  await settle();
  h.send({ type: 'refresh_usage' });
  await settle();
  assert.equal(fetches(query), 3, 'after 30 s the hanging fetch no longer holds back the next');
});

test('a failed plan usage fetch keeps the last figures and the timed fetches go on', async (t) => {
  mockClock(t);
  const h = start({ MOCK_USAGE: 'live' });
  const { query } = await h.open();
  await h.waitFor(limitsAt(10));
  await settle();
  const live = query.query.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET;
  query.query.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET = (opts) => {
    query.calls.push(['usage', opts]);
    return Promise.reject(new Error('429 Too Many Requests'));
  };
  const from = h.frames.length;
  t.mock.timers.tick(60_000);
  await settle();
  assert.equal(fetches(query), 2);
  assert.deepEqual(h.frames.slice(from), [], 'no limits, notice or session_closed');

  query.query.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET = live;
  t.mock.timers.tick(60_000);
  await h.waitFor(limitsAt(20), from);
});

test('closing the session stops the timed fetches', async (t) => {
  mockClock(t);
  const h = start({ MOCK_USAGE: 'live' });
  const { query } = await h.open();
  await h.waitFor(limitsAt(10));
  const closed = h.send({ type: 'close_session' });
  await h.waitFor(isReply(closed));
  t.mock.timers.tick(180_000);
  await settle();
  assert.equal(fetches(query), 1);
});

test('refresh_usage without an open session replies ok and fetches nothing', async () => {
  const h = start({ MOCK_USAGE: 'live' });
  const opened = queries.length;
  const id = h.send({ type: 'refresh_usage' });
  assert.deepEqual(await h.waitFor(isReply(id)), { type: 'reply', id, ok: true, data: {} });
  await settle();
  assert.equal(queries.length, opened);
  assert.equal(h.frames.length, 1);
});

test('a live mock reply writes a 5-minute cache', async () => {
  const h = start({ MOCK_USAGE: 'live' });
  await h.open();
  const from = h.frames.length;
  const id = h.turn('hello');
  const finished = await h.waitFor(isEvent('turn_finished', { turn: id }), from);
  assert.equal(finished.status, 'completed');
  assert.deepEqual(eventsNamed(h, 'cache', from).map(({ ttl }) => ttl), ['5m']);
  assert.deepEqual(eventsNamed(h, 'assistant_text', from).map(({ text }) => text), ['ok']);
});

// --- jobs ------------------------------------------------------------------------------

/** Runs the `jobs` scenario and resolves with where its frames start, its turn id and time span. */
async function runJobs(h) {
  const from = h.frames.length;
  const before = Date.now();
  const id = h.turn('jobs');
  await h.waitFor(isEvent('turn_finished', { turn: id }), from);
  return { from, id, before, after: Date.now() };
}

test('the jobs scenario sends the work Claude Code runs and leaves out its own', async () => {
  const h = start();
  await h.open();
  const { from, id, before, after } = await runJobs(h);
  const frames = h.frames.slice(from);
  const sent = eventsNamed(h, 'jobs', from);
  const lists = sent.map((frame) => frame.jobs);
  assert.deepEqual(
    lists.map((jobs) => jobs.map((job) => job.id)),
    [
      ['task_agent'],
      ['task_agent'],
      [],
      ['task_wf'],
      ['task_wf'],
      ['task_wf', 'task_shell'],
      ['task_wf', 'task_shell', 'task_bg'],
      ['task_wf', 'task_shell', 'task_bg', 'task_bg2'],
      ['task_wf', 'task_shell', 'task_bg'],
    ],
  );
  const turnStarted = frames.findIndex(isEvent('turn_started', { turn: id }));
  const turnFinished = frames.findIndex(isEvent('turn_finished', { turn: id }));
  assert.ok(turnStarted < frames.indexOf(sent[0]), 'the jobs come after turn_started');
  assert.ok(frames.indexOf(sent.at(-1)) < turnFinished, 'the jobs come before turn_finished');

  assert.equal(lists[0][0].last_tool, null);
  assert.equal(lists[1][0].last_tool, 'Grep');
  assert.deepEqual(lists[3][0].workflow, {
    name: 'build-execute',
    done: 0,
    failed: 0,
    queued: 0,
    total: 0,
    phases: [],
    agents: [],
  });
  const { agents, phases, ...counts } = lists[4][0].workflow;
  assert.deepEqual(counts, { name: 'build-execute', done: 1, failed: 1, queued: 1, total: 4 });
  assert.deepEqual(phases, [{ title: 'plan', done: 1, failed: 1, total: 4 }]);
  assert.equal(agents.length, 1);
  assert.equal(agents[0].label, 'plan #2 implement');
  assert.equal(agents[0].agent_type, 'implementer');
  assert.equal(agents[0].last_tool, 'Edit');
  assert.ok(agents[0].started_ms >= before - 30000 && agents[0].started_ms <= after - 30000);

  const last = lists.at(-1);
  assert.deepEqual(last.map((job) => job.kind), ['workflow', 'shell', 'agent']);
  assert.ok(last.every((job) => job.background === true));
  assert.equal(last[1].tool_use_id, 'toolu_s');
  assert.equal(last[2].agent_type, 'general');
  assert.ok(last.every((job) => typeof job.started_ms === 'number'));
  const named = everything(sent);
  for (const leftOut of ['task_ambient', 'task_dream', 'task_skip']) {
    assert.ok(!named.includes(leftOut), leftOut);
  }
});

test('the end of a turn keeps background jobs', async () => {
  const h = start();
  await h.open();
  const { from, id } = await runJobs(h);
  const finished = h.frames.findIndex(
    (frame, at) => at >= from && isEvent('turn_finished', { turn: id })(frame),
  );
  const next = h.turn('hello');
  await h.waitFor(isEvent('turn_finished', { turn: next }), finished + 1);
  await settle();
  assert.deepEqual(eventsNamed(h, 'jobs', finished), []);
  const last = eventsNamed(h, 'jobs', from).at(-1);
  assert.deepEqual(last.jobs.map((job) => job.id), ['task_wf', 'task_shell', 'task_bg']);
});

test('stop_job stops that job and its notification takes it off the list', async () => {
  const h = start();
  const { query } = await h.open();
  await runJobs(h);
  const from = h.frames.length;
  const id = h.send({ type: 'stop_job', job: 'task_shell' });
  const reply = await h.waitFor(isReply(id), from);
  assert.deepEqual(reply, { type: 'reply', id, ok: true, data: {} });
  const sent = await h.waitFor(isEvent('jobs'), from);
  assert.deepEqual(sent.jobs.map((job) => job.id), ['task_wf', 'task_bg']);
  assert.ok(h.frames.indexOf(reply) < h.frames.indexOf(sent), 'the reply comes first');
  const stops = query.calls.filter(([name]) => name === 'stopTask');
  assert.deepEqual(stops, [['stopTask', 'task_shell']]);
});

test('stop_job needs a session, a job id and a Claude Code that can stop one task', async () => {
  // (environment, open a session first, the frame's job field, code, message)
  const cases = [
    [{}, false, { job: 'task_shell' }, 'no_session', 'No Claude session is open.'],
    [{}, true, { job: '' }, 'bad_request', 'stop_job and read_job_output need a job id.'],
    [{}, true, {}, 'bad_request', 'stop_job and read_job_output need a job id.'],
    [
      { MOCK_NO_TASK_CALLS: '1' },
      true,
      { job: 'task_shell' },
      'unsupported',
      'This Claude Code cannot stop a single task.',
    ],
  ];
  for (const [env, opened, job, code, message] of cases) {
    const h = start(env);
    if (opened) {
      await h.open();
    }
    const id = h.send({ type: 'stop_job', ...job });
    const reply = await h.waitFor(isReply(id));
    assert.deepEqual(
      reply,
      { type: 'reply', id, ok: false, error: { code, message } },
      `${code}: ${JSON.stringify(job)}`,
    );
  }
});

test("read_job_output answers with the end of the shell's output", async () => {
  const h = start();
  const { query } = await h.open();
  await runJobs(h);
  const from = h.frames.length;
  const id = h.send({ type: 'read_job_output', job: 'task_shell' });
  const reply = await h.waitFor(isReply(id), from);
  assert.deepEqual(reply, {
    type: 'reply',
    id,
    ok: true,
    data: { output: '\u001b[32mVITE\u001b[0m ready on http://localhost:5173\n', truncated: false },
  });
  const reads = query.calls.filter(([name]) => name === 'getTaskOutput');
  assert.deepEqual(reads, [['getTaskOutput', 'task_shell']]);
});

test('read_job_output of an unknown job is an error reply', async () => {
  const h = start();
  await h.open();
  const id = h.send({ type: 'read_job_output', job: 'task_gone' });
  const reply = await h.waitFor(isReply(id));
  assert.deepEqual(reply, {
    type: 'reply',
    id,
    ok: false,
    error: { code: 'internal', message: 'No task found with ID: task_gone' },
  });
});

test('read_job_output needs a session, a job id and a Claude Code that can read one', async () => {
  // (environment, open a session first, the frame's job field, code, message)
  const cases = [
    [{}, false, { job: 'task_shell' }, 'no_session', 'No Claude session is open.'],
    [{}, true, { job: '' }, 'bad_request', 'stop_job and read_job_output need a job id.'],
    [{}, true, {}, 'bad_request', 'stop_job and read_job_output need a job id.'],
    [
      { MOCK_NO_TASK_CALLS: '1' },
      true,
      { job: 'task_shell' },
      'unsupported',
      "This Claude Code cannot read a task's output.",
    ],
  ];
  for (const [env, opened, job, code, message] of cases) {
    const h = start(env);
    if (opened) {
      await h.open();
    }
    const id = h.send({ type: 'read_job_output', ...job });
    const reply = await h.waitFor(isReply(id));
    assert.deepEqual(
      reply,
      { type: 'reply', id, ok: false, error: { code, message } },
      `${code}: ${JSON.stringify(job)}`,
    );
  }
});

/** The `jobs` events from frame `from` on until one with no jobs, after the turn `workflow`. */
async function runWorkflow(h) {
  const from = h.frames.length;
  const id = h.turn('workflow');
  await h.waitFor((frame) => isEvent('jobs')(frame) && frame.jobs.length === 0, from);
  return { from, id, sent: eventsNamed(h, 'jobs', from) };
}

test('a workflow that Claude starts from a script stays in the jobs after the turn until it ends', async () => {
  const h = start();
  await h.open();
  const { from, id, sent } = await runWorkflow(h);
  assert.deepEqual(
    sent.map((frame) => frame.jobs.map((job) => job.id)),
    [['task_flow'], ['task_flow'], ['task_flow'], ['task_flow'], []],
  );
  const finished = h.frames.findIndex(
    (frame, at) => at >= from && isEvent('turn_finished', { turn: id })(frame),
  );
  assert.ok(h.frames.indexOf(sent[1]) < finished, 'two lists come in the turn');
  assert.ok(finished < h.frames.indexOf(sent[2]), 'the others come after it');
  const [flow] = sent[0].jobs;
  assert.equal(flow.kind, 'workflow');
  assert.equal(flow.background, true);
  assert.equal(flow.tool_use_id, 'toolu_cc_wf');
  assert.equal(flow.description, 'Run the plans');
  assert.equal(flow.workflow.name, 'build-execute');
  const workflows = sent.slice(0, 4).map((frame) => frame.jobs[0].workflow);
  assert.deepEqual(
    workflows.map(({ done, failed, queued, total }) => ({ done, failed, queued, total })),
    [
      { done: 0, failed: 0, queued: 0, total: 0 },
      { done: 0, failed: 0, queued: 1, total: 3 },
      { done: 0, failed: 0, queued: 1, total: 3 },
      { done: 1, failed: 1, queued: 0, total: 3 },
    ],
  );
  assert.deepEqual(
    workflows.map((workflow) => workflow.agents.map((agent) => [agent.label, agent.last_tool])),
    [
      [],
      [
        ['plan-a #1 implement', null],
        ['plan-b #1 implement', null],
      ],
      [
        ['plan-a #1 implement', 'Edit'],
        ['plan-b #1 implement', 'Bash'],
      ],
      [['plan-b #2 implement', 'Read']],
    ],
  );
  assert.deepEqual(
    workflows.map((workflow) => workflow.phases),
    [
      [],
      [
        { title: 'plan-a', done: 0, failed: 0, total: 1 },
        { title: 'plan-b', done: 0, failed: 0, total: 2 },
      ],
      [
        { title: 'plan-a', done: 0, failed: 0, total: 1 },
        { title: 'plan-b', done: 0, failed: 0, total: 2 },
      ],
      [
        { title: 'plan-a', done: 1, failed: 0, total: 1 },
        { title: 'plan-b', done: 0, failed: 1, total: 2 },
      ],
    ],
  );
  const types = workflows.flatMap((workflow) => workflow.agents.map((agent) => agent.agent_type));
  assert.ok(types.length > 0 && types.every((type) => type === 'implementer'));
});

test('stop_job stops a workflow after the turn and its later progress never comes', async () => {
  const h = start({ MOCK_STEP_MS: '100' });
  const { query } = await h.open();
  const id = h.turn('workflow');
  await h.waitFor(isEvent('turn_finished', { turn: id }));
  const from = h.frames.length;
  const stop = h.send({ type: 'stop_job', job: 'task_flow' });
  const reply = await h.waitFor(isReply(stop), from);
  assert.equal(reply.ok, true);
  await h.waitFor((frame) => isEvent('jobs')(frame) && frame.jobs.length === 0, from);
  const next = h.turn('hello');
  await h.waitFor(isEvent('turn_finished', { turn: next }), from);
  assert.deepEqual(
    eventsNamed(h, 'jobs', from).map((frame) => frame.jobs),
    [[]],
  );
  const stops = query.calls.filter(([name]) => name === 'stopTask');
  assert.deepEqual(stops, [['stopTask', 'task_flow']]);
});

// --- subagents --------------------------------------------------------------------------

/** The `subagent_text` events from frame `from` on, as `[parent, kind, text]`. */
function subagentTexts(h, from = 0) {
  return eventsNamed(h, 'subagent_text', from).map(({ parent, kind, text }) => [
    parent,
    kind,
    text,
  ]);
}

test('a session forwards subagent text', async () => {
  const { query } = await start().open();
  assert.equal(query.options.forwardSubagentText, true);
});

test('subagent text, thinking, prompt, report and end reach Tandem', async () => {
  const h = start();
  await h.open();
  const { from } = await runJobs(h);
  assert.deepEqual(eventsNamed(h, 'subagent_text', from)[0], {
    type: 'event',
    event: 'subagent_text',
    parent: 'toolu_j',
    kind: 'prompt',
    text: 'Find the callers of parse.',
  });
  assert.deepEqual(subagentTexts(h, from), [
    ['toolu_j', 'prompt', 'Find the callers of parse.'],
    ['toolu_j', 'thinking', 'Search src for parse(.'],
    ['toolu_j', 'text', 'Searching src.'],
    ['toolu_j', 'text', 'parse is called once, in src/main.rs.'],
    ['toolu_j', 'ended', 'completed'],
    ['toolu_k', 'prompt', 'Watch the logs.'],
    ['toolu_m', 'prompt', 'Summarize the diff.'],
    ['toolu_m', 'ended', 'completed'],
    ['toolu_m', 'report', 'The diff renames parse to parse_args.'],
  ]);
  assert.deepEqual(
    eventsNamed(h, 'assistant_text', from).map(({ text }) => text),
    ['Started.'],
    "a subagent's text is not the main conversation's",
  );
});

test('a stopped subagent ends as stopped', async () => {
  const h = start();
  await h.open();
  await runJobs(h);
  const from = h.frames.length;
  h.send({ type: 'stop_job', job: 'task_bg' });
  await h.waitFor(isEvent('subagent_text', { parent: 'toolu_k' }), from);
  await settle();
  // The mock's notification has an empty summary, so no report comes.
  assert.deepEqual(subagentTexts(h, from), [['toolu_k', 'ended', 'stopped']]);
});

test('an ending sent twice is reported once, and the report still comes', async () => {
  const h = start();
  await h.open();
  const from = h.frames.length;
  const id = h.turn('ended twice');
  await h.waitFor(isEvent('turn_finished', { turn: id }), from);
  assert.deepEqual(subagentTexts(h, from), [
    ['toolu_e', 'prompt', 'Check.'],
    ['toolu_e', 'ended', 'completed'],
    ['toolu_e', 'report', 'Checked.'],
  ]);
});

test('a long subagent text is cut', () => {
  assert.equal(cutSubagentText('x'.repeat(20_000)), `${'x'.repeat(16_000)}\n…`);
  const exact = 'y'.repeat(16_000);
  assert.equal(cutSubagentText(exact), exact);
});

test('a subagent text is never cut inside a surrogate pair', () => {
  const cut = cutSubagentText(`${'x'.repeat(15_999)}😀${'y'.repeat(100)}`);
  assert.equal(cut, `${'x'.repeat(15_999)}\n…`);
  assert.doesNotMatch(JSON.stringify(cut), /\\ud[89ab]/i);
});

// --- turns Claude Code starts on its own ----------------------------------------------

test('a turn Claude Code starts on its own runs from its first main message to its result', async () => {
  const h = start();
  const { query } = await h.open();
  const from = h.frames.length;
  const id = h.turn('unprompted');
  await h.waitFor(isEvent('assistant_text', { text: 'The background agent finished.' }), from);
  const frames = h.frames.slice(from);
  const finished = frames.findIndex(isEvent('turn_finished', { turn: id }));
  const after = frames.slice(finished + 1);
  assert.deepEqual(
    after.map((frame) => frame.event),
    ['activity', 'unprompted_turn_started', 'progress', 'assistant_text'],
    'a subagent at work between turns starts no turn; the first main message does',
  );
  assert.equal(after[0].parent, 'toolu_bg');
  assert.deepEqual(after[1], { type: 'event', event: 'unprompted_turn_started' });
  assert.deepEqual([after[2].state, after[2].tool], ['responding', null]);

  const stop = h.send({ type: 'interrupt' });
  assert.deepEqual(await h.waitFor(isReply(stop)), { type: 'reply', id: stop, ok: true, data: {} });
  const ended = await h.waitFor(isEvent('unprompted_turn_finished'), from);
  assert.deepEqual(ended, { type: 'event', event: 'unprompted_turn_finished' });
  assert.ok(query.calls.some(([name]) => name === 'interrupt'), 'Claude Code was interrupted');
  await settle();
  const end = h.frames.indexOf(ended);
  assert.deepEqual(h.frames.slice(end + 1), [], 'no turn_finished: Tandem sent no turn');

  const next = h.turn('hello');
  const done = await h.waitFor(isEvent('turn_finished', { turn: next }), end);
  assert.equal(done.status, 'completed');
  assert.ok(
    !h.frames.slice(end).some(isEvent('unprompted_turn_started')),
    "Tandem's own turn is not one Claude Code started",
  );
});

test('an interrupt while no turn runs asks Claude Code for nothing', async () => {
  const h = start();
  const { query } = await h.open();
  const id = h.send({ type: 'interrupt' });
  assert.deepEqual(await h.waitFor(isReply(id)), { type: 'reply', id, ok: true, data: {} });
  await settle();
  assert.ok(!query.calls.some(([name]) => name === 'interrupt'));
});

// --- host frames -----------------------------------------------------------------------

test('hello replies with the versions', async () => {
  const h = start();
  const id = h.send({ type: 'hello' });
  assert.deepEqual(await h.waitFor(isReply(id)), {
    type: 'reply',
    id,
    ok: true,
    data: { protocol: 1, helper: '1.0.0', sdk: 'mock', claude_code: 'mock', node: process.version },
  });
});

test('an unknown frame type with an id is a bad request', async () => {
  const h = start();
  const id = h.send({ type: 'dance' });
  const reply = await h.waitFor(isReply(id));
  assert.equal(reply.ok, false);
  assert.equal(reply.error.code, 'bad_request');
});

test('a response with an unknown id is ignored', async () => {
  const h = start();
  h.send({ type: 'response', id: 'r99', ok: true, text: 'x' });
  await new Promise((resolve) => setImmediate(resolve));
  assert.deepEqual(h.frames, []);
});

test('shutdown replies and exits with code 0', async () => {
  const h = start();
  await h.open();
  const id = h.send({ type: 'shutdown' });
  assert.deepEqual(await h.waitFor(isReply(id)), { type: 'reply', id, ok: true, data: {} });
  assert.deepEqual(h.exits, [0]);
});

test('close answers every pending request', async () => {
  const h = start();
  const { query } = await h.open();
  const pending = query.options.canUseTool('Bash', { command: 'make install' }, { signal: signal() });
  await h.waitFor(isRequest('permission'));
  h.helper.close();
  assert.equal((await pending).behavior, 'deny');
});
