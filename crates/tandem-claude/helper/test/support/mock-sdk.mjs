// A stand-in for @anthropic-ai/claude-agent-sdk that plays scripted scenarios chosen by the
// text of each user message. It never starts Claude Code.

/**
 * Every `query` call, in order: `{ options, calls, prompts, cancelled, closed, query }`,
 * where `prompts` holds the user messages read so far, `cancelled` the steered messages an
 * interrupt dropped, `closed` is true once the query was closed and `query` is the returned
 * object.
 */
export const queries = [];

export function tool(name, description, shape, handler) {
  return { name, description, inputSchema: shape, handler };
}

export function createSdkMcpServer({ name, tools }) {
  return { type: 'sdk', name, tools };
}

const MODELS = [
  {
    value: 'default',
    displayName: 'Default (recommended)',
    description: 'd',
    supportedEffortLevels: ['low', 'high'],
  },
  { value: 'haiku', displayName: 'Haiku', description: 'h' },
];

const COMMANDS = [
  {
    name: 'compact',
    description: 'Free up context by summarizing the conversation so far',
    argumentHint: '<optional custom summarization instructions>',
  },
  {
    name: 'review',
    description: 'Review a pull request',
    argumentHint: '',
    aliases: ['pr-review'],
  },
];

const SUBSCRIBER = {
  email: 'user@example.test',
  subscriptionType: 'Claude Ultra',
  apiProvider: 'firstParty',
};

function accountFor(env) {
  switch (env?.MOCK_ACCOUNT) {
    case 'api_key':
      return { ...SUBSCRIBER, apiKeySource: 'ANTHROPIC_API_KEY' };
    case 'signed_out':
      return {};
    default:
      return { ...SUBSCRIBER };
  }
}

function assistantText(text) {
  return {
    type: 'assistant',
    parent_tool_use_id: null,
    message: { role: 'assistant', content: [{ type: 'text', text }] },
  };
}

const SUCCESS = { type: 'result', subtype: 'success', is_error: false };

/** The text of a user message's content: the string, or the last text block's text. */
function textOf(content) {
  if (typeof content === 'string') {
    return content;
  }
  const texts = Array.isArray(content) ? content.filter((block) => block?.type === 'text') : [];
  return texts.at(-1)?.text ?? '';
}

/**
 * `item` as Claude Code sends it in answer to `prompt`: a result without uuids of its own
 * says it consumed the prompt and that nothing is queued after it.
 */
function consuming(item, prompt) {
  if (item?.type !== 'result' || typeof prompt.uuid !== 'string' || item.user_message_uuids) {
    return item;
  }
  return { ...item, user_message_uuids: [prompt.uuid], queued_turn_count: 0 };
}

/**
 * What the naming query answers by default: a title in quotes with a period, as a model
 * might write it.
 */
export const TITLE_REPLY = '"Add a JSON output flag."';

/** The model the `tools` scenario's responses come from. */
export const TOOLS_MODEL = 'claude-opus-5-5';

/** Usage of the `tools` scenario's two main responses and of its subagent's response. */
export const TOOLS_USAGE = {
  first: {
    input_tokens: 10,
    cache_read_input_tokens: 0,
    cache_creation_input_tokens: 5000,
    cache_creation: { ephemeral_5m_input_tokens: 0, ephemeral_1h_input_tokens: 5000 },
    output_tokens: 20,
  },
  second: {
    input_tokens: 5,
    cache_read_input_tokens: 5000,
    cache_creation_input_tokens: 300,
    cache_creation: { ephemeral_5m_input_tokens: 0, ephemeral_1h_input_tokens: 300 },
    output_tokens: 40,
  },
  subagent: {
    input_tokens: 900,
    cache_read_input_tokens: 0,
    cache_creation_input_tokens: 0,
    output_tokens: 9,
  },
};

/** What `getContextUsage` answers when MOCK_USAGE is `ok` or `live`. */
export const CONTEXT_USAGE = {
  categories: [],
  totalTokens: 84_210,
  maxTokens: 200_000,
  rawMaxTokens: 200_000,
  percentage: 42,
  gridRows: [],
  model: TOOLS_MODEL,
  memoryFiles: [],
  mcpTools: [],
  agents: [],
  isAutoCompactEnabled: true,
  apiUsage: null,
};

/** What the experimental usage call answers when MOCK_USAGE is `ok` (`live` uses `liveUsage`). */
export const PLAN_USAGE = {
  session: {},
  subscription_type: 'max',
  rate_limits_available: true,
  rate_limits: {
    five_hour: { utilization: 37, resets_at: '2026-11-18T15:40:00Z' },
    seven_day: { utilization: 12, resets_at: '2026-11-23T09:00:00Z' },
    model_scoped: [{ display_name: 'Fable', utilization: 64, resets_at: '2026-11-23T09:00:00Z' }],
  },
  behaviors: null,
};

/** The usage of the main response in the `live` mode's default reply: a 5-minute cache write. */
export const LIVE_USAGE = {
  input_tokens: 12,
  cache_read_input_tokens: 0,
  cache_creation_input_tokens: 4000,
  cache_creation: { ephemeral_5m_input_tokens: 4000, ephemeral_1h_input_tokens: 0 },
  output_tokens: 8,
};

/**
 * What the experimental usage call answers in the `live` mode on its `call`th call
 * (from 1). The windows reset in the future and the 5-hour one is 10 points fuller on
 * each call (wrapping to 0 after 90), so each fetch shows on screen.
 */
export function liveUsage(call) {
  const later = (ms) => new Date(Date.now() + ms).toISOString();
  return {
    session: {},
    subscription_type: 'max',
    rate_limits_available: true,
    rate_limits: {
      five_hour: { utilization: (call * 10) % 100, resets_at: later(2 * 3_600_000) },
      seven_day: { utilization: 40, resets_at: later(3 * 86_400_000) },
      model_scoped: [{ display_name: 'Fable', utilization: 64, resets_at: later(3 * 86_400_000) }],
    },
    behaviors: null,
  };
}

function stream(event, parent = null) {
  return { type: 'stream_event', parent_tool_use_id: parent, event };
}

function blockStart(block) {
  return stream({ type: 'content_block_start', index: 0, content_block: block });
}

function assistantMessage(id, content, usage, parent = null) {
  return {
    type: 'assistant',
    parent_tool_use_id: parent,
    message: { id, role: 'assistant', model: TOOLS_MODEL, content, usage },
  };
}

function toolResults(parent, results) {
  return {
    type: 'user',
    parent_tool_use_id: parent,
    message: {
      role: 'user',
      content: results.map(([id, content, isError]) => ({
        type: 'tool_result',
        tool_use_id: id,
        content,
        ...(isError === undefined ? {} : { is_error: isError }),
      })),
    },
  };
}

const REQUESTING = { type: 'system', subtype: 'status', status: 'requesting' };

/**
 * A turn with tool calls (one by a subagent, one of Tandem's own), their results, thinking,
 * a compaction, a rate limit event and two main responses with cache usage.
 */
function* toolsScenario(cwd) {
  const { first, second, subagent } = TOOLS_USAGE;
  yield REQUESTING;
  yield stream({ type: 'message_start', message: { id: 'msg_1' } });
  yield blockStart({ type: 'thinking', thinking: '' });
  yield blockStart({ type: 'thinking', thinking: '' });
  yield blockStart({ type: 'tool_use', id: 'toolu_b', name: 'Bash', input: {} });
  yield assistantMessage(
    'msg_1',
    [
      {
        type: 'tool_use',
        id: 'toolu_b',
        name: 'Bash',
        input: { command: 'cargo test', description: 'Run tests' },
      },
    ],
    first,
  );
  yield blockStart({ type: 'tool_use', id: 'toolu_a', name: 'Agent', input: {} });
  yield assistantMessage(
    'msg_1',
    [
      {
        type: 'tool_use',
        id: 'toolu_a',
        name: 'Agent',
        input: { description: 'Find callers', subagent_type: 'explorer', prompt: 'p' },
      },
    ],
    first,
  );
  yield blockStart({ type: 'tool_use', id: 'toolu_t', name: 'mcp__tandem__show_step', input: {} });
  yield assistantMessage(
    'msg_1',
    [{ type: 'tool_use', id: 'toolu_t', name: 'mcp__tandem__show_step', input: { step: 1 } }],
    first,
  );
  yield stream({ type: 'content_block_start', index: 0, content_block: { type: 'text' } }, 'toolu_a');
  yield assistantMessage(
    'msg_sub',
    [
      {
        type: 'tool_use',
        id: 'toolu_r',
        name: 'Read',
        input: { file_path: `${cwd}/src/cli.rs`, offset: 1, limit: 20 },
      },
    ],
    subagent,
    'toolu_a',
  );
  yield toolResults('toolu_a', [['toolu_r', 'fn main() {}']]);
  yield toolResults(null, [
    ['toolu_b', [{ type: 'text', text: 'test result: FAILED' }], true],
    ['toolu_t', 'shown'],
    ['toolu_a', [{ type: 'text', text: 'Found 2 callers' }], false],
    ['toolu_unknown', 'nobody asked'],
  ]);
  yield { type: 'system', subtype: 'status', status: 'compacting' };
  yield REQUESTING;
  yield {
    type: 'rate_limit_event',
    rate_limit_info: {
      status: 'allowed_warning',
      rateLimitType: 'five_hour',
      utilization: 0.42,
      resetsAt: 1_763_480_000,
    },
  };
  yield stream({ type: 'message_start', message: { id: 'msg_2' } });
  yield blockStart({ type: 'text', text: '' });
  yield assistantMessage('msg_2', [{ type: 'text', text: 'Done.' }], second);
  yield {
    ...SUCCESS,
    modelUsage: {
      'claude-haiku-4-5': { contextWindow: 100_000 },
      [TOOLS_MODEL]: { contextWindow: 200_000 },
    },
  };
}

/**
 * A main response with cache usage, then the synthetic assistant message Claude Code sends
 * for an API error: model `<synthetic>`, `error` set and no usage.
 */
function* apiErrorScenario() {
  yield REQUESTING;
  yield stream({ type: 'message_start', message: { id: 'msg_ok' } });
  yield assistantMessage('msg_ok', [{ type: 'text', text: 'On it.' }], TOOLS_USAGE.second);
  yield REQUESTING;
  yield {
    type: 'assistant',
    parent_tool_use_id: null,
    error: 'rate_limit',
    message: {
      id: 'msg_synthetic',
      role: 'assistant',
      model: '<synthetic>',
      content: [{ type: 'text', text: "You've hit your limit" }],
      usage: {
        input_tokens: 0,
        output_tokens: 0,
        cache_read_input_tokens: 0,
        cache_creation_input_tokens: 0,
      },
    },
  };
  yield {
    type: 'result',
    subtype: 'success',
    is_error: true,
    modelUsage: { [TOOLS_MODEL]: { contextWindow: 200_000 } },
  };
}

export function query({ prompt, options }) {
  const record = { options, calls: [], prompts: [], cancelled: [], closed: false };
  queries.push(record);
  if (options.env?.MOCK_LOG) {
    // Stray library logging, which the helper must keep off stdout.
    console.log(`${options.env.MOCK_LOG} log`);
    console.info(`${options.env.MOCK_LOG} info`);
    console.warn(`${options.env.MOCK_LOG} warn`);
  }

  let closed = false;
  let resolveClosed;
  const closedSignal = new Promise((resolve) => {
    resolveClosed = resolve;
  });
  // Interrupts are counted so one that arrives before `hold` starts waiting still ends it.
  let interrupts = 0;
  let wakeInterrupt = null;
  /** Set by an interrupt with cancelQueued until the play loop reads an unsteered prompt. */
  let cancelQueued = false;
  /** The `live` mode's default replies so far, which number their message ids. */
  let liveReplies = 0;

  function interrupted() {
    if (interrupts > 0) {
      interrupts -= 1;
      return Promise.resolve();
    }
    return new Promise((resolve) => {
      wakeInterrupt = () => {
        interrupts -= 1;
        resolve();
      };
    });
  }

  function handlerFor(name) {
    const server = options.mcpServers?.tandem;
    const found = server?.tools?.find((candidate) => candidate.name === name);
    if (!found) {
      throw new Error(`mock sdk: no ${name} tool`);
    }
    return found.handler;
  }

  /** The naming query's answer, chosen by a word in the chat's first message. */
  async function* naming(content) {
    if (content.includes('name_hang')) {
      // Never answers; only close() ends it.
      await new Promise(() => {});
    }
    if (content.includes('name_fail')) {
      yield {
        type: 'result',
        subtype: 'error_during_execution',
        is_error: true,
        errors: ['naming failed'],
      };
      return;
    }
    yield assistantText(content.includes('name_blank') ? '  "."  ' : TITLE_REPLY);
    yield SUCCESS;
  }

  async function* play() {
    const input = prompt[Symbol.asyncIterator]();

    /** The next prompt for the running scenario, as Claude Code reads a steered message. */
    async function take() {
      const { value, done } = await input.next();
      if (!done) {
        record.prompts.push(value);
      }
      return value;
    }

    /** What Claude Code answers to the prompt `message`. */
    async function* reply(message) {
      switch (message.message.content) {
        case 'tools':
          yield* toolsScenario(options.cwd);
          break;
        case 'api_error':
          yield* apiErrorScenario();
          break;
        case 'cut_off':
          // A real response stopped by the output limit: it has an error and real usage.
          yield REQUESTING;
          yield {
            ...assistantMessage('msg_long', [{ type: 'text', text: 'Long' }], TOOLS_USAGE.second),
            error: 'max_output_tokens',
          };
          yield {
            type: 'result',
            subtype: 'success',
            is_error: true,
            modelUsage: { [TOOLS_MODEL]: { contextWindow: 200_000 } },
          };
          break;
        case 'plan':
          yield {
            type: 'stream_event',
            parent_tool_use_id: null,
            event: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'Here' } },
          };
          yield {
            type: 'assistant',
            parent_tool_use_id: null,
            message: {
              role: 'assistant',
              content: [
                {
                  type: 'tool_use',
                  id: 'toolu_1',
                  name: 'Read',
                  input: { file_path: `${options.cwd}/src/cli.rs` },
                },
              ],
            },
          };
          await handlerFor('propose_plan')(
            {
              goal: 'g',
              done_when: ['d'],
              steps: [{ kind: 'edit_file', target: 'src/cli.rs', summary: 's', language: 'rust' }],
            },
            {},
          );
          yield assistantText('Here is the plan.');
          yield SUCCESS;
          break;
        case 'ask': {
          const result = await options.canUseTool(
            'Bash',
            { command: 'npm install left-pad' },
            {
              signal: new AbortController().signal,
              title: 'Claude wants to run npm install left-pad',
            },
          );
          yield assistantText(result.behavior === 'allow' ? 'allowed' : 'denied');
          yield SUCCESS;
          break;
        }
        case 'hold':
          await interrupted();
          yield {
            type: 'result',
            subtype: 'error_during_execution',
            is_error: true,
            errors: ['interrupted'],
          };
          break;
        case 'commands':
          yield {
            type: 'system',
            subtype: 'commands_changed',
            commands: [{ name: 'deploy', description: 'Deploy', argumentHint: '<env>' }],
          };
          yield assistantText('ok');
          yield SUCCESS;
          break;
        case 'limit':
          yield {
            type: 'assistant',
            parent_tool_use_id: null,
            error: 'rate_limit',
            message: { role: 'assistant', content: [] },
          };
          yield { type: 'result', subtype: 'success', is_error: true };
          break;
        case 'steer_fold': {
          // Claude Code folds the steered message into the running turn.
          const next = await take();
          yield assistantText(`folded ${textOf(next.message.content)}`);
          yield { ...SUCCESS, user_message_uuids: [message.uuid, next.uuid], queued_turn_count: 0 };
          break;
        }
        case 'steer_late': {
          // The steered message comes after the turn's result, as a turn of its own.
          yield assistantText('first');
          const next = await take();
          yield { ...SUCCESS, user_message_uuids: [message.uuid], queued_turn_count: 1 };
          yield assistantText(`then ${textOf(next.message.content)}`);
          yield { ...SUCCESS, user_message_uuids: [next.uuid], queued_turn_count: 0 };
          break;
        }
        case 'steer_between':
          // A result says a steered message is queued; an interrupt then drops it unanswered.
          await take();
          yield { ...SUCCESS, user_message_uuids: [message.uuid], queued_turn_count: 1 };
          await interrupted();
          break;
        case 'steer_then_hold': {
          // Claude Code goes on with the steered message and works on it until interrupted.
          const next = await take();
          yield { ...SUCCESS, user_message_uuids: [message.uuid], queued_turn_count: 1 };
          yield assistantText(`then ${textOf(next.message.content)}`);
          await interrupted();
          yield {
            type: 'result',
            subtype: 'error_during_execution',
            is_error: true,
            errors: ['interrupted'],
            user_message_uuids: [next.uuid],
            queued_turn_count: 0,
          };
          break;
        }
        default:
          if (options.env?.MOCK_USAGE === 'live') {
            liveReplies += 1;
            yield REQUESTING;
            yield assistantMessage(
              `msg_live_${liveReplies}`,
              [{ type: 'text', text: 'ok' }],
              LIVE_USAGE,
            );
            yield { ...SUCCESS, modelUsage: { [TOOLS_MODEL]: { contextWindow: 200_000 } } };
          } else {
            yield assistantText('ok');
            yield SUCCESS;
          }
          break;
      }
    }

    for (;;) {
      const { value: message, done } = await input.next();
      if (done) {
        return;
      }
      if (cancelQueued && message.priority === 'next') {
        // Claude Code drops the steered messages an interrupt with cancelQueued cancelled.
        record.cancelled.push(message);
        continue;
      }
      cancelQueued = false;
      record.prompts.push(message);
      yield {
        type: 'system',
        subtype: 'init',
        apiKeySource: options.env?.MOCK_INIT_KEY ?? 'none',
        session_id: 's',
        ...(message.message.content === 'tools' ? { model: TOOLS_MODEL } : {}),
      };
      // Only the naming query sets persistSession to false.
      if (options.persistSession === false) {
        yield* naming(message.message.content);
        continue;
      }
      for await (const item of reply(message)) {
        yield consuming(item, message);
      }
    }
  }

  const messages = play();
  const done = { done: true, value: undefined };

  function control(name) {
    return (value) => {
      record.calls.push([name, value]);
      return Promise.resolve();
    };
  }

  /**
   * The usage calls, present only when MOCK_USAGE asks for them: `ok` answers
   * `CONTEXT_USAGE` and `PLAN_USAGE`, `live` answers `CONTEXT_USAGE` and a fuller
   * `liveUsage` on each call, `fail` rejects and `throw` throws.
   */
  function usageCalls() {
    const mode = options.env?.MOCK_USAGE;
    if (mode === undefined) {
      return {};
    }
    const answer = (name, value) => (opts) => {
      record.calls.push([name, opts]);
      if (mode === 'throw') {
        throw new Error(`${name} threw`);
      }
      if (mode === 'fail') {
        return Promise.reject(new Error(`${name} failed`));
      }
      return Promise.resolve(typeof value === 'function' ? value() : value);
    };
    let fetches = 0;
    return {
      getContextUsage: answer('getContextUsage', CONTEXT_USAGE),
      usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET: answer(
        'usage',
        mode === 'live' ? () => liveUsage(++fetches) : PLAN_USAGE,
      ),
    };
  }

  const handle = {
    ...usageCalls(),
    [Symbol.asyncIterator]() {
      return this;
    },
    next() {
      if (closed) {
        return Promise.resolve(done);
      }
      return Promise.race([messages.next(), closedSignal]);
    },
    return() {
      return Promise.resolve(done);
    },
    initializationResult() {
      if (options.resume === 'missing-session') {
        return Promise.reject(
          new Error(
            `Claude Code returned an error result: No conversation found with session ID: ${options.resume}`,
          ),
        );
      }
      return Promise.resolve({
        account: accountFor(options.env),
        models: MODELS.map((model) => ({ ...model })),
        commands: COMMANDS.map((command) => ({ ...command })),
        claude_code_version: '2.1.325',
      });
    },
    interrupt(opts) {
      record.calls.push(['interrupt', opts]);
      if (opts?.cancelQueued) {
        cancelQueued = true;
      }
      interrupts += 1;
      const wake = wakeInterrupt;
      wakeInterrupt = null;
      wake?.();
      return Promise.resolve();
    },
    setModel: control('setModel'),
    // Refuses a mode the way Claude Code does.
    setPermissionMode(mode) {
      record.calls.push(['setPermissionMode', mode]);
      if (mode === 'bypassPermissions' && options.allowDangerouslySkipPermissions !== true) {
        return Promise.reject(
          new Error(
            'Cannot set permission mode to bypassPermissions because the session was not launched with --dangerously-skip-permissions',
          ),
        );
      }
      if (mode === 'auto' && options.env?.MOCK_AUTO === 'unavailable') {
        return Promise.reject(
          new Error('Cannot set permission mode to auto: auto mode unavailable for this model'),
        );
      }
      return Promise.resolve();
    },
    applyFlagSettings: control('applyFlagSettings'),
    close() {
      record.closed = true;
      if (!closed) {
        closed = true;
        resolveClosed(done);
      }
    },
  };
  record.query = handle;
  return handle;
}
