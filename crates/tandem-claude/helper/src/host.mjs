// Routes wire protocol frames from Tandem to the session, and lets the session ask Tandem
// questions (tool calls and permission cards) whose answers come back as `response` frames.

import path from 'node:path';
import { readAttachments, userContent } from './attachments.mjs';
import { PROTOCOL_VERSION } from './frames.mjs';
import { NAME_TIMEOUT_MS, nameTask } from './naming.mjs';
import { PERMISSION_MODES, POLICIES } from './policy.mjs';
import { codedError, createSession } from './session.mjs';

const CLOSING_ANSWER = { ok: false, allow: false, text: 'Tandem is closing.' };

function logError(what, error) {
  process.stderr.write(`tandem-claude-helper: ${what}: ${String(error?.message ?? error)}\n`);
}

/**
 * Exactly one of `session_id` and `resume` names the conversation; a mode and a policy, when
 * given, must be known.
 */
function checkOpenFrame(frame) {
  const named = [frame.session_id, frame.resume].filter(
    (value) => typeof value === 'string' && value !== '',
  );
  if (typeof frame.cwd !== 'string' || !path.isAbsolute(frame.cwd) || named.length !== 1) {
    throw codedError(
      'bad_request',
      'open_session needs an absolute cwd and exactly one of session_id and resume.',
    );
  }
  if (frame.permission_mode !== undefined && !PERMISSION_MODES.has(frame.permission_mode)) {
    throw codedError('bad_request', `Unknown permission mode: ${String(frame.permission_mode)}`);
  }
  if (frame.policy !== undefined && !POLICIES.has(frame.policy)) {
    throw codedError('bad_request', `Unknown policy: ${String(frame.policy)}`);
  }
}

/** A task name needs the project folder and the task's first message. */
function checkNameFrame(frame) {
  if (
    typeof frame.cwd !== 'string' ||
    !path.isAbsolute(frame.cwd) ||
    typeof frame.text !== 'string' ||
    frame.text.trim() === ''
  ) {
    throw codedError('bad_request', 'name_task needs an absolute cwd and a non-empty text.');
  }
}

/** stop_job and read_job_output name a job by its id. */
function checkJobFrame(frame) {
  if (typeof frame.job !== 'string' || frame.job === '') {
    throw codedError('bad_request', 'stop_job and read_job_output need a job id.');
  }
}

export function createHelper({
  sdk,
  write,
  versions,
  env,
  onExit,
  nameTimeoutMs = NAME_TIMEOUT_MS,
}) {
  const pending = new Map();
  let nextRequest = 1;
  let session = null;
  /** One abort controller per running task naming. */
  const namings = new Set();

  function askHost(request) {
    const id = `r${nextRequest}`;
    nextRequest += 1;
    let settle;
    const answer = new Promise((resolve) => {
      settle = resolve;
    });
    answer.requestId = id;
    pending.set(id, settle);
    try {
      write({ type: 'request', id, ...request });
    } catch (error) {
      pending.delete(id);
      settle({ ok: false, allow: false, text: `Tandem could not be asked: ${error.message}` });
    }
    return answer;
  }

  function emit(event) {
    write({ type: 'event', ...event });
  }

  function closeSession() {
    const closing = session;
    session = null;
    closing?.close();
  }

  async function handle(frame) {
    const { id } = frame;
    let replied = false;
    const reply = (data) => {
      replied = true;
      write({ type: 'reply', id, ok: true, data });
    };
    try {
      switch (frame.type) {
        case 'hello':
          reply({
            protocol: PROTOCOL_VERSION,
            helper: versions.helper,
            sdk: versions.sdk,
            claude_code: versions.claudeCode,
            node: process.version,
          });
          return;
        case 'open_session': {
          checkOpenFrame(frame);
          closeSession();
          const opening = createSession({ sdk, emit, askHost, open: frame, env });
          session = opening;
          try {
            reply(await opening.open());
          } catch (error) {
            if (session === opening) {
              session = null;
            }
            throw error;
          }
          return;
        }
        case 'turn': {
          const current = session;
          if (!current) {
            throw codedError('no_session', 'No Claude session is open.');
          }
          current.assertCanStart(frame);
          const blocks = await readAttachments(frame.attachments);
          // The session may have closed, or another turn started, while the files were read.
          if (session !== current) {
            throw codedError('no_session', 'No Claude session is open.');
          }
          current.assertCanStart(frame);
          reply({});
          await current.runTurn({ ...frame, content: userContent(frame.text, blocks) });
          return;
        }
        case 'steer': {
          const current = session;
          if (!current) {
            throw codedError('no_session', 'No Claude session is open.');
          }
          current.assertCanSteer(frame);
          const blocks = await readAttachments(frame.attachments);
          // The session may have closed while the files were read; steer checks the turn.
          if (session !== current) {
            throw codedError('no_session', 'No Claude session is open.');
          }
          current.steer(userContent(frame.text, blocks));
          reply({});
          return;
        }
        case 'name_task': {
          checkNameFrame(frame);
          // Not tied to the session: a separate one-shot query that sends no events.
          const naming = new AbortController();
          namings.add(naming);
          try {
            const title = await nameTask({
              sdk,
              env,
              cwd: frame.cwd,
              text: frame.text,
              timeoutMs: nameTimeoutMs,
              signal: naming.signal,
            });
            reply({ title });
          } finally {
            namings.delete(naming);
          }
          return;
        }
        case 'interrupt':
          // Not awaited: the reply means the interrupt was requested, and the turn's own
          // turn_finished event follows it.
          session?.interrupt();
          reply({});
          return;
        case 'refresh_usage':
          // The reply only says the fetch was asked for; new figures follow as a `limits`
          // event. Without an open session there is nothing to fetch.
          session?.refreshUsage();
          reply({});
          return;
        case 'set_standing':
          // The rules for tool calls outside a turn of Tandem's: a policy and a permission mode.
          if (!session) {
            throw codedError('no_session', 'No Claude session is open.');
          }
          session.setStanding(frame);
          reply({});
          return;
        case 'close_session':
          closeSession();
          reply({});
          return;
        case 'stop_job':
          checkJobFrame(frame);
          if (!session) {
            throw codedError('no_session', 'No Claude session is open.');
          }
          // The reply means Claude Code took the request; the job leaves the list when its
          // task_notification comes.
          await session.stopJob(frame.job);
          reply({});
          return;
        case 'read_job_output':
          checkJobFrame(frame);
          if (!session) {
            throw codedError('no_session', 'No Claude session is open.');
          }
          reply(await session.readJobOutput(frame.job));
          return;
        case 'shutdown':
          close();
          reply({});
          onExit(0);
          return;
        case 'response': {
          const settle = pending.get(frame.id);
          if (settle) {
            pending.delete(frame.id);
            settle(frame);
          }
          return;
        }
        default:
          if (typeof id === 'number') {
            throw codedError('bad_request', `Unknown frame type: ${frame.type}`);
          }
          return;
      }
    } catch (error) {
      if (replied || typeof id !== 'number') {
        logError(`handling ${frame.type} failed`, error);
        return;
      }
      write({
        type: 'reply',
        id,
        ok: false,
        error: { code: error.code ?? 'internal', message: String(error.message ?? error) },
      });
    }
  }

  function close() {
    closeSession();
    // No naming Claude Code process outlives the helper.
    const running = [...namings];
    namings.clear();
    for (const controller of running) {
      controller.abort();
    }
    const waiting = [...pending.values()];
    pending.clear();
    for (const settle of waiting) {
      settle({ ...CLOSING_ANSWER });
    }
  }

  return { handle, close };
}
