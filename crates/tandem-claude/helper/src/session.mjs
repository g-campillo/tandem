// One long-lived Claude Agent SDK session per task. Turns are pushed into a streaming input
// queue so the same session serves discuss, guided, check, takeover and agent turns.

import { randomUUID } from 'node:crypto';
import { checkAccount, checkInit } from './auth.mjs';
import { activityFor, head, toolDetail, toolOutput } from './activity.mjs';
import { scrubEnv } from './env.mjs';
import { JOB_MESSAGES, createJobTracker } from './jobs.mjs';
import {
  EDITING_POLICIES,
  EDIT_TOOLS,
  OUTSIDE_PROJECT_MESSAGE,
  PERMISSION_MODES,
  POLICIES,
  decide,
  editRefusal,
  hookOutput,
  insideProject,
  isMcpEdit,
  mayEdit,
} from './policy.mjs';
import {
  QUESTION_TOOL,
  UNANSWERED_CAPABILITY,
  answeredInput,
  questionRequest,
} from './questions.mjs';
import { TANDEM_TOOL_NAMES, createTandemServer } from './tools.mjs';
import {
  autoCompactAt,
  contextCategories,
  contextTokens,
  contextWindowOf,
  createCacheLedger,
  createLimits,
  limitsFromRateLimit,
  limitsFromUsage,
  percentOf,
} from './usage.mjs';

const HOOK_FAILURE_MESSAGE = 'Tandem could not check this action.';
const DECLINED_MESSAGE = 'The user declined this in Tandem.';
const STOPPED_MESSAGE = 'Claude Code stopped.';
const MISSING_CONVERSATION = /No conversation found with session ID/;
const TANDEM_TOOL_PREFIX = 'mcp__tandem__';
/** While the session is open, the plan's usage is fetched this often. */
const USAGE_POLL_MS = 60_000;
/** A fetch Tandem asks for is skipped when the last one started less than this long ago. */
const USAGE_MIN_GAP_MS = 10_000;
/** A fetch that has not answered after this long no longer holds back the next one. */
const USAGE_FETCH_WAIT_MS = 30_000;
/** The model of the assistant message Claude Code makes up to report an API error. */
const SYNTHETIC_MODEL = '<synthetic>';
const THINKING_BLOCKS = new Set(['thinking', 'redacted_thinking']);
const TOOL_BLOCKS = new Set(['tool_use', 'server_tool_use', 'mcp_tool_use']);
const SUBAGENT_TEXT_LIMIT = 16000;

const FRIENDLY_ERRORS = {
  authentication_failed: 'Claude is signed out. Run `claude auth login`, then press Reconnect.',
  billing_error: 'Claude reported a billing problem with this account.',
  rate_limit: "Your Claude plan's usage limit was reached. Try again later.",
  overloaded: 'Claude is overloaded right now. Try again.',
};

const DECLINED = {
  behavior: 'deny',
  message: DECLINED_MESSAGE,
  decisionClassification: 'user_reject',
};

/** An error carrying a wire protocol error code. */
export function codedError(code, message) {
  const error = new Error(message);
  error.code = code;
  return error;
}

function messageOf(error) {
  return String(error?.message ?? error);
}

/** Claude Code's slash commands as Tandem takes them; entries without a name are dropped. */
export function commandList(commands) {
  return (Array.isArray(commands) ? commands : [])
    .filter((command) => typeof command?.name === 'string' && command.name !== '')
    .map((command) => ({
      name: command.name,
      description: typeof command.description === 'string' ? command.description : '',
      argument_hint: typeof command.argumentHint === 'string' ? command.argumentHint : '',
      aliases: Array.isArray(command.aliases)
        ? command.aliases.filter((alias) => typeof alias === 'string')
        : [],
    }));
}

/** The uuids of the user messages a result says its turn consumed, or null when it does not say. */
export function consumedUuids(message) {
  if (Array.isArray(message?.user_message_uuids)) {
    return message.user_message_uuids.filter((uuid) => typeof uuid === 'string');
  }
  return typeof message?.user_message_uuid === 'string' ? [message.user_message_uuid] : null;
}

/**
 * Whether Claude Code goes on after `message` with a steered message it has not consumed
 * yet (`waiting`). Without uuids, `queued_turn_count` tells; without either, it does not.
 */
export function turnContinues(message, waiting, consumed) {
  if (waiting.size === 0) {
    return false;
  }
  if (consumed !== null) {
    return true;
  }
  return typeof message?.queued_turn_count === 'number' && message.queued_turn_count > 0;
}

/** The notice for steered messages Claude never read because the user stopped the turn. */
export function unreadNotice(count) {
  return count === 1
    ? 'Claude stopped before reading your last message.'
    : `Claude stopped before reading your last ${count} messages.`;
}

/**
 * A subagent's text cut to SUBAGENT_TEXT_LIMIT characters, so one frame stays small. The cut
 * never splits a surrogate pair, which would put a lone surrogate on the wire.
 */
export function cutSubagentText(text) {
  return text.length > SUBAGENT_TEXT_LIMIT ? `${head(text, SUBAGENT_TEXT_LIMIT)}\n…` : text;
}

/**
 * The SDK's prompt: yields pushed user messages, waits while empty, and returns only after
 * `end()`. Keeping it open keeps the session alive between turns.
 */
function createInputQueue() {
  const items = [];
  let ended = false;
  let wake = null;

  function notify() {
    const resume = wake;
    wake = null;
    resume?.();
  }

  return {
    push(item) {
      if (!ended) {
        items.push(item);
        notify();
      }
    },
    end() {
      ended = true;
      notify();
    },
    async *[Symbol.asyncIterator]() {
      for (;;) {
        if (ended) {
          return;
        }
        if (items.length > 0) {
          yield items.shift();
        } else {
          await new Promise((resolve) => {
            wake = resolve;
          });
        }
      }
    },
  };
}

function deny(message) {
  return { behavior: 'deny', message, decisionClassification: 'user_reject' };
}

/** The Claude Code permission mode that carries out Tandem's `mode` in a turn with `policy`. */
function sdkMode(mode, policy) {
  if (mode === 'bypass') {
    return 'bypassPermissions';
  }
  if (mode === 'auto') {
    return 'auto';
  }
  return EDITING_POLICIES.has(policy) ? 'acceptEdits' : 'default';
}

export function createSession({ sdk, emit, askHost, open: openFrame, env }) {
  const cwd = openFrame.cwd;
  const queue = createInputQueue();
  let q = null;
  let current = null;
  let refused = false;
  let ready = false;
  let closed = false;
  let assistantError = null;
  /** The capabilities Claude Code listed in its init message. */
  let capabilities = new Set();
  const applied = {
    model: openFrame.model ?? 'default',
    effort: openFrame.effort ?? null,
    mode: 'default',
  };
  /** Tool calls shown in Tandem whose result has not come back yet, by tool use id. */
  const shownTools = new Set();
  /** The last progress sent in the running turn, as `state:tool`. */
  let progress = null;
  let sessionModel = null;
  /**
   * The main conversation's context: its last response's size, window and model, the
   * number of the figure last taken (`seq`, see `contextFigures`), and the categories last
   * sent with a figure (`sentParts`, as JSON).
   */
  const context = { used: null, max: null, model: null, sent: null, sentParts: null, seq: 0 };
  /**
   * Numbers the context figures in the order they come from: each ask for the context
   * size and each main response takes the next one, so an answer to an earlier ask never
   * replaces a newer figure.
   */
  let contextFigures = 0;
  const cacheLedger = createCacheLedger();
  /** When the main conversation's latest request went out, until its response arrives. */
  let requestedAt = null;
  /** The main response being streamed: its message id and when it started. */
  let responseStart = null;
  /** The message id of the last main response the cache ledger recorded. */
  let lastResponseId;
  const limits = createLimits();
  /** When the last fetch of the plan's usage started (epoch ms), or null before the first. */
  let limitsAskedAt = null;
  /** The fetch still running, if any: only one runs at a time. */
  let limitsFetch = null;
  /** The timer of the next timed fetch. */
  let limitsTimer = null;
  /** The work Claude Code runs beside the conversation, and the list last sent to Tandem. */
  const jobs = createJobTracker();
  let sentJobs = '[]';
  /**
   * Claude Code runs a turn of its own, one Tandem did not send (such as after a background
   * task finished). The SDK sends nothing when such a turn starts, so its first main
   * message starts it and its result ends it.
   */
  let unprompted = false;
  /**
   * The rules for tool calls outside a turn of Tandem's: background subagents and workflows
   * that outlive their turn, and turns Claude Code starts by itself. Tandem derives the
   * policy from Who builds and gives the user's permission mode, with `open_session` and
   * `set_standing`.
   */
  const standing = {
    policy: POLICIES.has(openFrame.policy) ? openFrame.policy : 'discuss',
    mode: PERMISSION_MODES.has(openFrame.permission_mode) ? openFrame.permission_mode : 'ask',
  };
  /** The latest change of Claude Code's permission mode for work outside a turn. */
  let standingChange = Promise.resolve();

  /** The rules a tool call is decided with: the running turn's, else the standing ones. */
  function rulesNow() {
    return current
      ? { policy: current.policy, mode: current.mode, outsideTurn: false }
      : { policy: standing.policy, mode: standing.mode, outsideTurn: true };
  }

  /**
   * Puts Claude Code in the standing rules' permission mode while work runs outside a turn
   * (a job is listed, or Claude Code runs a turn of its own); a turn sets its own mode, as
   * before. A mode Claude Code refuses changes nothing: Tandem's checks still use the
   * standing mode, and what Claude Code asks about reaches `canUseTool`.
   */
  function applyStanding() {
    standingChange = standingChange.then(async () => {
      if (current || closed || !ready || !q || (!unprompted && jobs.list().length === 0)) {
        return;
      }
      const target = sdkMode(standing.mode, standing.policy);
      if (applied.mode === target) {
        return;
      }
      try {
        await q.setPermissionMode(target);
        applied.mode = target;
      } catch {
        // Claude Code keeps its mode; the checks above still follow the standing rules.
      }
    });
    return standingChange;
  }

  /** Replaces the standing rules; a running turn keeps its own until it ends. */
  function setStanding({ policy, permission_mode: mode }) {
    if (!POLICIES.has(policy)) {
      throw codedError('bad_request', `Unknown policy: ${String(policy)}`);
    }
    if (!PERMISSION_MODES.has(mode)) {
      throw codedError('bad_request', `Unknown permission mode: ${String(mode)}`);
    }
    standing.policy = policy;
    standing.mode = mode;
    applyStanding();
  }

  /** This session's subagents by task id, kept until Claude Code's notification about them. */
  const subagents = new Map();

  async function preToolUse(input) {
    try {
      const { policy, mode, outsideTurn } = rulesNow();
      return hookOutput(
        decide({
          policy,
          mode,
          outsideTurn,
          tool: input.tool_name,
          input: input.tool_input ?? {},
          cwd,
        }),
      );
    } catch {
      return hookOutput({ decision: 'deny', reason: HOOK_FAILURE_MESSAGE });
    }
  }

  /**
   * The host's response to `answer` (an `askHost` promise), or `null` once `signal` aborts
   * first, after telling Tandem with the event `cancelEvent`.
   */
  function awaitHost(answer, signal, cancelEvent) {
    return new Promise((resolve) => {
      let settled = false;
      const cancel = () => {
        if (settled) {
          return;
        }
        settled = true;
        emit({ event: cancelEvent, id: answer.requestId });
        resolve(null);
      };
      if (signal?.aborted) {
        cancel();
        return;
      }
      signal?.addEventListener('abort', cancel, { once: true });
      answer.then((response) => {
        if (settled) {
          return;
        }
        settled = true;
        signal?.removeEventListener('abort', cancel);
        resolve(response);
      });
    });
  }

  function canUseTool(toolName, input, options = {}) {
    const args = input ?? {};
    if (toolName === QUESTION_TOOL) {
      // Claude Code asks for AskUserQuestion in every permission mode: it needs the user.
      const answer = askHost({ request: 'question', questions: questionRequest(args) });
      return awaitHost(answer, options.signal, 'question_cancelled').then((response) =>
        response === null
          ? { ...DECLINED }
          : {
              behavior: 'allow',
              updatedInput: answeredInput(args, response, capabilities.has(UNANSWERED_CAPABILITY)),
              decisionClassification: 'user_temporary',
            },
      );
    }
    const { policy, mode, outsideTurn } = rulesNow();
    if (isMcpEdit(toolName, args) && !mayEdit(policy, mode, outsideTurn)) {
      return Promise.resolve(deny(editRefusal(policy)));
    }
    if (EDIT_TOOLS.has(toolName)) {
      if (!mayEdit(policy, mode, outsideTurn)) {
        return Promise.resolve(deny(editRefusal(policy)));
      }
      const target = args.file_path ?? args.notebook_path;
      const blocked = options.blockedPath;
      if (
        typeof target !== 'string' ||
        target === '' ||
        !insideProject(cwd, target) ||
        (blocked && !insideProject(cwd, blocked))
      ) {
        return Promise.resolve(deny(OUTSIDE_PROJECT_MESSAGE));
      }
    }
    if (mode === 'bypass') {
      // Bypass never shows a card: whatever Claude Code still asks about is allowed.
      return Promise.resolve({
        behavior: 'allow',
        updatedInput: args,
        decisionClassification: 'user_temporary',
      });
    }
    const answer = askHost({
      request: 'permission',
      tool: toolName,
      title: options.title ?? `Claude wants to use ${toolName}`,
      detail: options.description ?? options.decisionReason ?? '',
      command: toolName === 'Bash' ? String(args.command ?? '') : null,
      path: options.blockedPath ?? args.file_path ?? null,
    });
    return awaitHost(answer, options.signal, 'permission_cancelled').then((response) =>
      response?.allow === true
        ? { behavior: 'allow', updatedInput: args, decisionClassification: 'user_temporary' }
        : { ...DECLINED },
    );
  }

  function buildOptions() {
    return {
      cwd,
      env: scrubEnv(env ?? {}),
      includePartialMessages: true,
      // A subagent's text and thinking come too (as messages with parent_tool_use_id), so
      // Tandem can show what it does. Without this only its tool calls come.
      forwardSubagentText: true,
      permissionMode: 'default',
      canUseTool,
      hooks: { PreToolUse: [{ hooks: [preToolUse], onFailure: 'block' }] },
      mcpServers: { tandem: createTandemServer({ sdk, askHost }) },
      allowedTools: ['Grep', 'Glob', 'WebSearch', 'WebFetch', ...TANDEM_TOOL_NAMES],
      disallowedTools: [
        'AskUserQuestion',
        'EnterPlanMode',
        'ExitPlanMode',
        'EnterWorktree',
        'ExitWorktree',
      ],
      // Claude writes option previews as HTML fragments, which Tandem's question dialog shows.
      toolConfig: { askUserQuestion: { previewFormat: 'html' } },
      systemPrompt: { type: 'preset', preset: 'claude_code', append: openFrame.system_append },
      settingSources: openFrame.use_my_setup ? ['user', 'project', 'local'] : [],
      ...(openFrame.use_my_setup ? { skills: 'all' } : { strictMcpConfig: true }),
      // Code Mode is always on: Claude can answer with one script that makes many tool
      // calls. Claude Code takes this switch from an SDK app only in the env block of its
      // flag settings (this option, the CLI's --settings); in the process env it is
      // refused. Each call inside a script still reaches the PreToolUse hook and
      // canUseTool on its own. When Claude Code cannot use Code Mode (an older model, or
      // the account does not have it), the session uses the ordinary tools.
      settings: { env: { CLAUDE_CODE_EXPERIMENTAL_CODE_MODE: '1' } },
      ...(openFrame.model && openFrame.model !== 'default' ? { model: openFrame.model } : {}),
      ...(openFrame.effort ? { effort: openFrame.effort } : {}),
      // Claude Code accepts setPermissionMode('bypassPermissions') only in a session launched
      // for it, so only a bypass session gets the flag; ask and auto sessions start exactly
      // as before.
      ...(openFrame.permission_mode === 'bypass' ? { allowDangerouslySkipPermissions: true } : {}),
      // Claude Code exits with an error when given both, so exactly one is passed.
      ...(openFrame.resume ? { resume: openFrame.resume } : { sessionId: openFrame.session_id }),
      stderr: (text) => process.stderr.write(text),
    };
  }

  function finishTurn(status, error) {
    if (!current) {
      return;
    }
    const turn = current.id;
    current = null;
    assistantError = null;
    progress = null;
    emit({ event: 'turn_finished', turn, status, error: status === 'error' ? error : null });
    applyStanding();
  }

  /** Ends the session on purpose: nothing more reaches the SDK and no session_closed is sent. */
  function stop() {
    closed = true;
    if (limitsTimer !== null) {
      clearTimeout(limitsTimer);
      limitsTimer = null;
    }
    queue.end();
    try {
      q?.close();
    } catch (error) {
      process.stderr.write(`tandem-claude-helper: closing the session failed: ${messageOf(error)}\n`);
    }
  }

  function onInit(message) {
    capabilities = new Set(
      (Array.isArray(message.capabilities) ? message.capabilities : []).filter(
        (name) => typeof name === 'string',
      ),
    );
    const verdict = checkInit(message);
    if (verdict.ok) {
      return;
    }
    emit({ event: 'auth_refused', reason: verdict.reason, detail: verdict.detail });
    finishTurn('error', verdict.detail);
    refused = true;
    stop();
  }

  /** Sends `progress` while a turn runs, when it differs from the last one sent. */
  function reportProgress(state, tool = null) {
    const key = `${state}:${tool ?? ''}`;
    if ((!current && !unprompted) || key === progress) {
      return;
    }
    progress = key;
    emit({ event: 'progress', state, tool });
  }

  function reportModel(model) {
    if (typeof model === 'string' && model !== '' && model !== sessionModel) {
      sessionModel = model;
      emit({ event: 'session_info', model });
    }
  }

  /** A main message came: when no turn runs, it starts a turn of Claude Code's own. */
  function noticeUnprompted() {
    if (current || unprompted || closed) {
      return;
    }
    unprompted = true;
    progress = null;
    emit({ event: 'unprompted_turn_started' });
    applyStanding();
  }

  /** Sends the whole job list when it differs from the last one sent. */
  function reportJobs() {
    const list = jobs.list();
    const key = JSON.stringify(list);
    if (key !== sentJobs) {
      sentJobs = key;
      emit({ event: 'jobs', jobs: list });
    }
  }

  /** Sends a subagent's prompt, text, thinking, report or end. */
  function reportSubagentText(parent, kind, text) {
    if (
      typeof parent !== 'string' ||
      parent === '' ||
      typeof text !== 'string' ||
      text.trim() === ''
    ) {
      return;
    }
    emit({ event: 'subagent_text', parent, kind, text: cutSubagentText(text) });
  }

  /** Sends what a task message says about a subagent: its prompt, how it ended, and a
   *  background one's report. */
  function noteSubagent(message) {
    const job = jobs.get(message.task_id);
    if (job?.kind === 'agent' && job.tool_use_id) {
      if (!subagents.has(message.task_id)) {
        reportSubagentText(job.tool_use_id, 'prompt', message.prompt);
      }
      subagents.set(message.task_id, {
        call: job.tool_use_id,
        background: job.background,
        ended: false,
      });
      return;
    }
    const agent = subagents.get(message.task_id);
    if (!agent || job) {
      return;
    }
    // Claude Code can end a task with task_updated and then send its notification.
    const status = message.status ?? message.patch?.status;
    if (!agent.ended && typeof status === 'string') {
      agent.ended = true;
      reportSubagentText(agent.call, 'ended', status === 'killed' ? 'stopped' : status);
    }
    if (message.subtype === 'task_notification') {
      // A foreground subagent's report is already the result of its Agent call.
      if (agent.background) {
        reportSubagentText(agent.call, 'report', message.summary);
      }
      subagents.delete(message.task_id);
    }
  }

  /**
   * Sends the context size when the window is known and it changed. `parts`, from
   * Claude Code's context answer, adds what fills the window (`categories`) and where
   * auto-compact runs (`auto_compact_at`); a figure with other parts than the last ones
   * sent goes out even when its size is the same. A live figure has no parts: Tandem
   * keeps the last ones.
   */
  function reportContext(used, max, model, parts = null) {
    const percent = percentOf(used, max);
    const key = `${used}/${max}`;
    const partsKey = parts === null ? null : JSON.stringify(parts);
    const known = key === context.sent && (partsKey === null || partsKey === context.sentParts);
    if (closed || percent === null || known) {
      return;
    }
    context.sent = key;
    if (partsKey !== null) {
      context.sentParts = partsKey;
    }
    emit({ event: 'usage_context', used, max, percent, model: model ?? null, ...(parts ?? {}) });
  }

  function reportLimits(update, source) {
    if (!closed && limits.merge(update)) {
      emit({ event: 'limits', ...limits.snapshot(), source });
    }
  }

  /**
   * A main-conversation response: its usage is the live context size, and the first
   * message of each response goes into the prompt cache ledger, stamped with the time its
   * request went out (Claude Code stamps the dispatch time), else when it began streaming.
   * The message Claude Code makes up for an API error (such as a rate limit) carries no
   * real usage, so it changes neither; a real response with an error (such as one cut off
   * by the output limit) still counts.
   */
  function onMainUsage(message) {
    const usage = message.message?.usage;
    if (usage === null || typeof usage !== 'object') {
      return;
    }
    if (
      message.message.model === SYNTHETIC_MODEL ||
      (message.error && contextTokens(usage) === 0)
    ) {
      return;
    }
    if (typeof message.message.model === 'string') {
      context.model = message.message.model;
    }
    context.used = contextTokens(usage);
    contextFigures += 1;
    context.seq = contextFigures;
    reportContext(context.used, context.max, context.model);
    const id = message.message.id;
    if (id !== undefined && id === lastResponseId) {
      return;
    }
    lastResponseId = id;
    const started = responseStart?.id === id ? responseStart.at : null;
    const at = requestedAt ?? started ?? Date.now();
    requestedAt = null;
    const cache = cacheLedger.record(at, usage);
    if (cache) {
      emit({ event: 'cache', ...cache });
    }
  }

  function onAssistant(message) {
    if (message.error) {
      assistantError = message.error;
    }
    const main = message.parent_tool_use_id === null;
    if (main) {
      noticeUnprompted();
      onMainUsage(message);
    }
    const content = message.message?.content;
    if (!Array.isArray(content)) {
      return;
    }
    for (const block of content) {
      if (block?.type === 'text' && main && typeof block.text === 'string' && block.text !== '') {
        emit({ event: 'assistant_text', text: block.text });
      } else if (!main && block?.type === 'text') {
        reportSubagentText(message.parent_tool_use_id, 'text', block.text);
      } else if (!main && block?.type === 'thinking') {
        // A redacted_thinking block carries nothing to show.
        reportSubagentText(message.parent_tool_use_id, 'thinking', block.thinking);
      } else if (block?.type === 'tool_use') {
        const input = block.input ?? {};
        const activity = activityFor(block.name, input, cwd);
        if (activity) {
          const id = typeof block.id === 'string' ? block.id : null;
          if (id !== null) {
            shownTools.add(id);
          }
          emit({
            event: 'activity',
            kind: activity.kind,
            label: activity.label,
            id,
            tool: block.name,
            parent: message.parent_tool_use_id ?? null,
            detail: toolDetail(block.name, input, cwd),
          });
        }
      }
    }
  }

  /** Results of the tool calls Tandem showed, from a user message's `tool_result` blocks. */
  function onUser(message) {
    const content = message.message?.content;
    if (!Array.isArray(content)) {
      return;
    }
    for (const block of content) {
      if (block?.type !== 'tool_result' || !shownTools.delete(block.tool_use_id)) {
        continue;
      }
      const { output, truncated } = toolOutput(block.content);
      emit({
        event: 'tool_result',
        id: block.tool_use_id,
        output,
        is_error: block.is_error === true,
        truncated,
      });
    }
  }

  function onStreamEvent(message) {
    if (message.parent_tool_use_id !== null) {
      return;
    }
    noticeUnprompted();
    const event = message.event;
    switch (event?.type) {
      case 'message_start':
        responseStart = { id: event.message?.id, at: Date.now() };
        break;
      case 'content_block_start': {
        const block = event.content_block;
        if (THINKING_BLOCKS.has(block?.type)) {
          reportProgress('thinking');
        } else if (block?.type === 'text') {
          reportProgress('responding');
        } else if (TOOL_BLOCKS.has(block?.type)) {
          const name = typeof block.name === 'string' ? block.name : null;
          reportProgress('tool', name?.startsWith(TANDEM_TOOL_PREFIX) ? null : name);
        }
        break;
      }
      case 'content_block_delta':
        if (event.delta?.type === 'text_delta' && typeof event.delta.text === 'string') {
          emit({ event: 'text_delta', text: event.delta.text });
        }
        break;
      default:
        break;
    }
  }

  function onSystem(message) {
    if (message.subtype === 'init') {
      onInit(message);
      if (!refused) {
        reportModel(message.model);
      }
    } else if (message.subtype === 'status') {
      if (message.status === 'compacting') {
        reportProgress('compacting');
      } else if (message.status === 'requesting') {
        requestedAt = Date.now();
        reportProgress('working');
      }
    } else if (JOB_MESSAGES.has(message.subtype)) {
      // Sent whether or not a Tandem turn runs: jobs go on after the turn.
      if (jobs.handle(message)) {
        reportJobs();
      }
      noteSubagent(message);
    } else if (message.subtype === 'commands_changed') {
      // The SDK documents that clients replace their list with this one.
      emit({ event: 'commands', commands: commandList(message.commands) });
    }
  }

  /**
   * Asks Claude Code how full the context is; without an answer, the last response tells.
   * An answer that comes after a newer figure (a later response, or the answer to a later
   * ask) is dropped. Before the first main response an empty context is no figure: Claude
   * Code has not measured the session yet, but the window it names is kept. The answer also
   * says what fills the window, which goes out with the figure.
   */
  async function refreshContext() {
    const ask = q?.getContextUsage;
    if (typeof ask === 'function' && !closed) {
      contextFigures += 1;
      const asked = contextFigures;
      try {
        const answer = await ask.call(q, { detail: 'summary' });
        if (asked < context.seq) {
          return;
        }
        if (Number.isFinite(answer?.totalTokens) && answer.maxTokens > 0) {
          context.seq = asked;
          context.max = answer.maxTokens;
          if (typeof answer.model === 'string') {
            context.model = answer.model;
          }
          if (answer.totalTokens > 0 || context.used !== null) {
            const categories = contextCategories(answer);
            const parts =
              categories === null ? null : { categories, auto_compact_at: autoCompactAt(answer) };
            reportContext(answer.totalTokens, answer.maxTokens, context.model, parts);
          }
          return;
        }
      } catch {
        // An older Claude Code, or a session in the middle of closing: estimate instead.
      }
    }
    if (context.used !== null) {
      reportContext(context.used, context.max, context.model);
    }
  }

  /** Asks Claude Code for the plan's limits; the call is experimental and may be missing. */
  async function refreshLimits() {
    const ask = q?.usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET;
    if (typeof ask !== 'function' || closed) {
      return;
    }
    try {
      reportLimits(limitsFromUsage(await ask.call(q, { skipBehaviors: true })), 'usage');
    } catch {
      // The limits stay as the rate limit events left them.
    }
  }

  /**
   * Fetches the plan's limits, unless a fetch is still running, and sets the next timed
   * fetch USAGE_POLL_MS from now. A fetch that has not answered after USAGE_FETCH_WAIT_MS
   * stops holding back the next one; its answer, if it still comes, counts.
   */
  function fetchLimits() {
    if (closed || refused || !ready) {
      return;
    }
    if (limitsTimer !== null) {
      clearTimeout(limitsTimer);
    }
    limitsTimer = setTimeout(fetchLimits, USAGE_POLL_MS);
    limitsTimer.unref?.();
    if (limitsFetch !== null) {
      return;
    }
    limitsAskedAt = Date.now();
    let waiting;
    const giveUp = new Promise((resolve) => {
      waiting = setTimeout(resolve, USAGE_FETCH_WAIT_MS);
      waiting.unref?.();
    });
    const fetch = Promise.race([refreshLimits(), giveUp]).finally(() => {
      clearTimeout(waiting);
      if (limitsFetch === fetch) {
        limitsFetch = null;
      }
    });
    limitsFetch = fetch;
  }

  /** Tandem asks for the plan's limits now, as when its window became active. */
  function requestLimits() {
    if (limitsAskedAt !== null && Date.now() - limitsAskedAt < USAGE_MIN_GAP_MS) {
      return;
    }
    fetchLimits();
  }

  function onResult(message) {
    const window = contextWindowOf(message.modelUsage, context.model);
    if (window !== null) {
      context.max = window;
    }
    // A turn Claude Code started on its own ends its foreground jobs too.
    if (jobs.endTurn()) {
      reportJobs();
    }
    if (unprompted) {
      unprompted = false;
      if (!current) {
        progress = null;
      }
      emit({ event: 'unprompted_turn_finished' });
    }
    if (!current) {
      return;
    }
    const consumed = consumedUuids(message);
    for (const uuid of consumed ?? []) {
      current.waiting.delete(uuid);
    }
    let status = 'completed';
    if (current.interrupting) {
      status = 'interrupted';
    } else if (message.is_error) {
      status = 'error';
    }
    let error = null;
    if (status === 'error') {
      if (assistantError) {
        error = FRIENDLY_ERRORS[assistantError] ?? assistantError;
      } else if (Array.isArray(message.errors) && message.errors.length > 0) {
        error = message.errors.join('; ');
      } else {
        error = message.subtype ?? 'error';
      }
    }
    if (
      current.steered > 0 &&
      !current.interrupting &&
      turnContinues(message, current.waiting, consumed)
    ) {
      // Claude Code goes on with a steered message: the turn is not over yet.
      assistantError = null;
      current.between = true;
      refreshContext().catch(() => {});
      return;
    }
    const unread =
      current.interrupting && current.steered > 0 && consumed !== null ? current.waiting.size : 0;
    finishTurn(status, error);
    if (unread > 0) {
      emit({ event: 'notice', text: unreadNotice(unread) });
    }
    // The plan's limits come from the timed fetches, not after each turn.
    refreshContext().catch(() => {});
  }

  function onMessage(message) {
    if (
      current &&
      (message?.type === 'assistant' || message?.type === 'stream_event') &&
      message.parent_tool_use_id === null
    ) {
      // Claude answers again, so the turn is no longer between two results.
      current.between = false;
    }
    switch (message?.type) {
      case 'system':
        onSystem(message);
        break;
      case 'stream_event':
        onStreamEvent(message);
        break;
      case 'assistant':
        onAssistant(message);
        break;
      case 'user':
        onUser(message);
        break;
      case 'rate_limit_event':
        reportLimits(limitsFromRateLimit(message.rate_limit_info), 'rate_limit_event');
        break;
      case 'result':
        onResult(message);
        break;
      default:
        break;
    }
  }

  async function pump() {
    let failure = null;
    try {
      for await (const message of q) {
        onMessage(message);
      }
    } catch (error) {
      failure = error;
    }
    const reason = failure ? messageOf(failure) : STOPPED_MESSAGE;
    finishTurn('error', reason);
    // Before the session is open, open() reports the failure in its reply instead.
    if (!closed && ready) {
      emit({ event: 'session_closed', reason });
    }
  }

  async function openSession() {
    let init;
    try {
      q = sdk.query({ prompt: queue, options: buildOptions() });
      pump().catch((error) => {
        process.stderr.write(`tandem-claude-helper: the session failed: ${messageOf(error)}\n`);
      });
      init = await q.initializationResult();
    } catch (error) {
      close();
      const message = messageOf(error);
      throw codedError(MISSING_CONVERSATION.test(message) ? 'resume_failed' : 'spawn_failed', message);
    }
    const auth = checkAccount(init?.account);
    if (!auth.ok) {
      refused = true;
      stop();
    }
    ready = true;
    if (auth.ok) {
      // After the open reply is written, so these never arrive before it.
      setImmediate(() => {
        refreshContext().catch(() => {});
        fetchLimits();
      });
    }
    return {
      auth,
      account: {
        subscription: init?.account?.subscriptionType ?? null,
        provider: init?.account?.apiProvider ?? null,
      },
      claude_code_version: init?.claude_code_version ?? null,
      models: (init?.models ?? []).map((model) => ({
        value: model.value,
        name: model.displayName,
        description: model.description ?? '',
        efforts: model.supportedEffortLevels ?? [],
      })),
      commands: commandList(init?.commands),
    };
  }

  function assertCanStart(turn) {
    if (refused) {
      throw codedError('auth_refused', 'Claude Code is not using your Claude subscription.');
    }
    if (closed || !ready) {
      throw codedError('no_session', 'The Claude session is not open.');
    }
    if (current) {
      throw codedError('busy', 'Claude is already working on a turn.');
    }
    if (!POLICIES.has(turn.policy)) {
      throw codedError('bad_request', `Unknown policy: ${String(turn.policy)}`);
    }
    if (turn.permission_mode !== undefined && !PERMISSION_MODES.has(turn.permission_mode)) {
      throw codedError('bad_request', `Unknown permission mode: ${String(turn.permission_mode)}`);
    }
    // Files may be sent alone, without text.
    const attached = Array.isArray(turn.attachments) && turn.attachments.length > 0;
    if (typeof turn.text !== 'string' || (turn.text === '' && !attached)) {
      throw codedError('bad_request', 'A turn needs a non-empty text or an attached file.');
    }
  }

  /** Throws `no_turn` unless Claude Code runs a turn that Tandem has not asked to stop. */
  function assertTurnTakesSteer() {
    if (!current || !current.queued || current.interrupting) {
      throw codedError('no_turn', 'Claude is not working on a turn that can take a message.');
    }
  }

  function assertCanSteer(frame) {
    if (refused) {
      throw codedError('auth_refused', 'Claude Code is not using your Claude subscription.');
    }
    if (closed || !ready) {
      throw codedError('no_session', 'The Claude session is not open.');
    }
    assertTurnTakesSteer();
    // Files may be sent alone, as in a turn.
    const attached = Array.isArray(frame.attachments) && frame.attachments.length > 0;
    if (typeof frame.text !== 'string' || (frame.text === '' && !attached)) {
      throw codedError('bad_request', 'A message needs a non-empty text or an attached file.');
    }
  }

  /** Gives the running turn another user message, which Claude reads at its next step. */
  function steer(content) {
    assertTurnTakesSteer();
    const uuid = randomUUID();
    current.waiting.add(uuid);
    current.steered += 1;
    queue.push({
      type: 'user',
      message: { role: 'user', content },
      parent_tool_use_id: null,
      priority: 'next',
      uuid,
    });
  }

  async function apply(what, key, value, change) {
    if (applied[key] === value) {
      return;
    }
    try {
      await change();
      applied[key] = value;
    } catch (error) {
      emit({ event: 'notice', text: `Could not apply ${what}: ${messageOf(error)}` });
    }
  }

  /**
   * Puts Claude Code in the turn's permission mode. A mode Claude Code refuses (auto is not
   * available for the account or model, bypass is switched off or the session was not
   * opened for it) falls back to ask for this turn, and Tandem is told.
   */
  async function applyMode(turn) {
    const target = sdkMode(turn.mode, turn.policy);
    if (turn.mode !== 'ask' && applied.mode !== target) {
      try {
        await q.setPermissionMode(target);
        applied.mode = target;
        return;
      } catch (error) {
        emit({ event: 'permission_mode_fallback', wanted: turn.mode, reason: messageOf(error) });
        turn.mode = 'ask';
      }
    }
    const mode = sdkMode(turn.mode, turn.policy);
    await apply('the permission mode', 'mode', mode, () => q.setPermissionMode(mode));
  }

  /** `content` is the message for Claude when it differs from `text` (files are attached). */
  async function runTurn({
    id,
    text,
    content,
    policy,
    model,
    effort,
    permission_mode: wanted = 'ask',
  }) {
    const uuid = randomUUID();
    const turn = {
      id,
      policy,
      mode: wanted,
      interrupting: false,
      queued: false,
      /** The uuids of the turn's user messages Claude Code has not consumed yet. */
      waiting: new Set([uuid]),
      /** How many steered messages the turn was given. */
      steered: 0,
      /** True after a result when Claude Code goes on with a steered message. */
      between: false,
    };
    current = turn;
    await standingChange;
    const wantedModel = model ?? 'default';
    const wantedEffort = effort ?? null;
    await apply('the model', 'model', wantedModel, () =>
      q.setModel(wantedModel === 'default' ? undefined : wantedModel),
    );
    await apply('the effort level', 'effort', wantedEffort, () =>
      q.applyFlagSettings({ effortLevel: wantedEffort }),
    );
    await applyMode(turn);
    if (current !== turn) {
      // The session ended while the settings were applied; the turn is already finished.
      return;
    }
    progress = null;
    shownTools.clear();
    emit({ event: 'turn_started', turn: id });
    if (turn.interrupting) {
      // Stopped while the settings were applied: Claude never sees the message.
      finishTurn('interrupted', null);
      return;
    }
    queue.push({
      type: 'user',
      message: { role: 'user', content: content ?? text },
      parent_tool_use_id: null,
      uuid,
    });
    turn.queued = true;
  }

  /** Stops the running turn: Tandem's, or one Claude Code started on its own. */
  async function interrupt() {
    if ((!current && !unprompted) || !q) {
      return;
    }
    if (current) {
      current.interrupting = true;
      if (!current.queued) {
        // Nothing is running in Claude Code yet; runTurn sees the flag and finishes the turn.
        return;
      }
    }
    // Claude Code's own turn has no turn of Tandem's, so nothing was steered into it.
    const turn = current;
    const between = turn?.between ?? false;
    try {
      // Steered messages Claude has not read yet are dropped with the turn.
      await q.interrupt((turn?.steered ?? 0) > 0 ? { cancelQueued: true } : undefined);
    } catch {
      // The turn ends on its own; a failed interrupt changes nothing Tandem can act on.
    }
    if (between && current === turn) {
      // Claude Code is idle with nothing left to answer, so no result ends the turn.
      const unread = turn.waiting.size;
      finishTurn('interrupted', null);
      if (unread > 0) {
        emit({ event: 'notice', text: unreadNotice(unread) });
      }
    }
  }

  function close() {
    stop();
  }

  return {
    open: openSession,
    assertCanStart,
    runTurn,
    assertCanSteer,
    steer,
    interrupt,
    setStanding,
    /** Asks Claude Code to stop job `job`; a task_notification follows when it has. */
    async stopJob(job) {
      if (!q) {
        throw codedError('no_session', 'No Claude session is open.');
      }
      if (typeof q.stopTask !== 'function') {
        throw codedError('unsupported', 'This Claude Code cannot stop a single task.');
      }
      await q.stopTask(job);
    },
    /** The latest output of job `job` (a shell or a monitor): its last 8 KiB, with escape sequences. */
    async readJobOutput(job) {
      if (!q) {
        throw codedError('no_session', 'No Claude session is open.');
      }
      // A runtime method of the SDK's query that its type declarations leave out.
      if (typeof q.getTaskOutput !== 'function') {
        throw codedError('unsupported', "This Claude Code cannot read a task's output.");
      }
      const read = await q.getTaskOutput(job);
      return {
        output: typeof read?.output === 'string' ? read.output : '',
        truncated: read?.truncated === true,
      };
    },
    close,
    /** Fetches the plan's limits now unless one started under 10 s ago; never awaited. */
    refreshUsage: requestLimits,
    get busy() {
      return current !== null;
    },
  };
}
