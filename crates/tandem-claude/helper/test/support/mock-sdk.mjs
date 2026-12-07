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

/**
 * The input of the `question` scenarios: a single choice with HTML previews, then a multiple
 * choice.
 */
export const QUESTION_INPUT = {
  questions: [
    {
      question: 'Which layout should the page use?',
      header: 'Layout',
      multiSelect: false,
      options: [
        {
          label: 'Sidebar',
          description: 'Navigation on the left',
          preview: '<p><b>Sidebar</b> layout</p><script>document.body.textContent=1</script>',
        },
        {
          label: 'Top bar',
          description: 'Navigation across the top',
          preview: '<p><b>Top bar</b> layout, <a href=https://example.com>a link</a></p>',
        },
      ],
    },
    {
      question: 'Which checks should run?',
      header: 'Checks',
      multiSelect: true,
      options: [
        { label: 'Tests', description: 'cargo test' },
        { label: 'Lint', description: 'cargo clippy' },
      ],
    },
  ],
};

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

/**
 * What `getContextUsage` answers when MOCK_USAGE is `ok` or `live`. Its categories add up
 * like Claude Code's: the parts in use make `totalTokens`, then the buffer and the free rest
 * fill the window.
 */
export const CONTEXT_USAGE = {
  categories: [
    { id: 'system_prompt', name: 'System prompt', tokens: 3_100, color: 'promptBorder', kind: 'used' },
    { id: 'system_tools', name: 'System tools', tokens: 14_200, color: 'inactive', kind: 'used' },
    { id: 'mcp_tools', name: 'MCP tools', tokens: 1_300, color: 'cyan_FOR_SUBAGENTS_ONLY', kind: 'used' },
    {
      id: 'mcp_tools_deferred',
      name: 'MCP tools (deferred)',
      tokens: 5_000,
      color: 'inactive',
      isDeferred: true,
      kind: 'deferred',
    },
    { id: 'memory_files', name: 'Memory files', tokens: 2_400, color: 'claude', kind: 'used' },
    { id: 'skills', name: 'Skills', tokens: 900, color: 'warning', kind: 'used' },
    { id: 'messages', name: 'Messages', tokens: 62_310, color: 'purple_FOR_SUBAGENTS_ONLY', kind: 'used' },
    { id: 'autocompact_buffer', name: 'Autocompact buffer', tokens: 33_000, color: 'inactive', kind: 'buffer' },
    { id: 'free_space', name: 'Free space', tokens: 82_790, color: 'promptBorder', kind: 'free' },
  ],
  totalTokens: 84_210,
  maxTokens: 200_000,
  rawMaxTokens: 200_000,
  percentage: 42,
  gridRows: [],
  model: TOOLS_MODEL,
  memoryFiles: [],
  mcpTools: [],
  agents: [],
  autoCompactThreshold: 167_000,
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

/** An assistant message with one tool call, from the main conversation or a subagent. */
function toolUse(id, name, input, parent = null) {
  return {
    type: 'assistant',
    parent_tool_use_id: parent,
    message: { role: 'assistant', content: [{ type: 'tool_use', id, name, input }] },
  };
}

/** Claude Code's message that a task started. */
function taskStarted(fields) {
  return { type: 'system', subtype: 'task_started', ...fields };
}

/**
 * Claude Code's task messages: a subagent with its own text and a tool call, a workflow, a
 * background shell, two background subagents, and tasks Tandem leaves out. The workflow comes
 * as Claude Code 2.1.334 sends one: named in background_tasks_changed first, and without
 * is_backgrounded. The workflow, the shell and `task_bg` still run when the turn ends; they
 * go into `liveJobs` as they start, so `stopTask` can stop them.
 */
function* jobsScenario(cwd, liveJobs) {
  const now = Date.now();
  yield REQUESTING;
  yield toolUse('toolu_j', 'Agent', {
    description: 'Find callers',
    subagent_type: 'explorer',
    prompt: 'Find the callers of parse.',
  });
  yield taskStarted({
    task_id: 'task_agent',
    tool_use_id: 'toolu_j',
    description: 'Find callers',
    subagent_type: 'explorer',
    task_type: 'local_agent',
    is_backgrounded: false,
    prompt: 'Find the callers of parse.',
  });
  yield {
    type: 'assistant',
    parent_tool_use_id: 'toolu_j',
    message: {
      role: 'assistant',
      content: [
        { type: 'thinking', thinking: 'Search src for parse(.' },
        { type: 'text', text: 'Searching src.' },
        {
          type: 'tool_use',
          id: 'toolu_g',
          name: 'Grep',
          input: { pattern: 'parse\\(', path: `${cwd}/src` },
        },
      ],
    },
  };
  yield toolResults('toolu_j', [['toolu_g', 'src/main.rs:3: parse(args)']]);
  yield {
    type: 'system',
    subtype: 'task_progress',
    task_id: 'task_agent',
    tool_use_id: 'toolu_j',
    description: 'Find callers',
    last_tool_name: 'Grep',
    usage: { total_tokens: 900, tool_uses: 1, duration_ms: 1200 },
  };
  yield {
    type: 'assistant',
    parent_tool_use_id: 'toolu_j',
    message: {
      role: 'assistant',
      content: [{ type: 'text', text: 'parse is called once, in src/main.rs.' }],
    },
  };
  yield {
    type: 'system',
    subtype: 'task_notification',
    task_id: 'task_agent',
    tool_use_id: 'toolu_j',
    status: 'completed',
    output_file: '',
    summary: 'parse is called once, in src/main.rs.',
  };
  yield toolResults(null, [['toolu_j', 'parse is called once, in src/main.rs.']]);
  liveJobs.add('task_wf');
  // Claude Code names a new background task before its task_started, which has no
  // is_backgrounded for a workflow.
  yield {
    type: 'system',
    subtype: 'background_tasks_changed',
    tasks: [{ task_id: 'task_wf', task_type: 'local_workflow', description: 'Run the plan' }],
  };
  yield taskStarted({
    task_id: 'task_wf',
    task_type: 'local_workflow',
    workflow_name: 'build-execute',
    description: 'Run the plan',
  });
  yield {
    type: 'system',
    subtype: 'task_progress',
    task_id: 'task_wf',
    description: 'plan: plan #2 implement',
    last_tool_name: 'plan #2 implement',
    usage: { total_tokens: 0, tool_uses: 0, duration_ms: 0 },
    workflow_progress: [
      { type: 'workflow_phase', index: 0, title: 'plan', kind: 'sequential' },
      {
        type: 'workflow_agent',
        index: 0,
        label: 'plan #1 implement',
        phaseIndex: 0,
        phaseTitle: 'plan',
        state: 'done',
        queuedAt: now - 90000,
        startedAt: now - 90000,
      },
      {
        type: 'workflow_agent',
        index: 1,
        label: 'plan #1 review',
        phaseIndex: 0,
        phaseTitle: 'plan',
        state: 'error',
        startedAt: now - 60000,
      },
      {
        type: 'workflow_agent',
        index: 2,
        label: 'plan #2 implement',
        phaseIndex: 0,
        phaseTitle: 'plan',
        agentType: 'implementer',
        state: 'progress',
        startedAt: now - 30000,
        lastToolName: 'Edit',
      },
      {
        type: 'workflow_agent',
        index: 3,
        label: 'plan #3 implement',
        phaseIndex: 0,
        phaseTitle: 'plan',
        state: 'start',
        queuedAt: now - 10000,
      },
      { type: 'workflow_log', message: 'started' },
    ],
  };
  yield toolUse('toolu_s', 'Bash', {
    command: 'npm run dev',
    description: 'Start the dev server',
    run_in_background: true,
  });
  liveJobs.add('task_shell');
  yield taskStarted({
    task_id: 'task_shell',
    tool_use_id: 'toolu_s',
    task_type: 'local_bash',
    description: 'Start the dev server',
    is_backgrounded: true,
  });
  yield toolResults(null, [['toolu_s', 'Command running in background with ID: task_shell']]);
  yield toolUse('toolu_k', 'Agent', {
    description: 'Watch the logs',
    subagent_type: 'general',
    prompt: 'Watch the logs.',
    run_in_background: true,
  });
  liveJobs.add('task_bg');
  yield taskStarted({
    task_id: 'task_bg',
    tool_use_id: 'toolu_k',
    task_type: 'local_agent',
    description: 'Watch the logs',
    subagent_type: 'general',
    is_backgrounded: true,
    prompt: 'Watch the logs.',
  });
  yield toolResults(null, [['toolu_k', 'Async agent launched.']]);
  yield toolUse('toolu_m', 'Agent', {
    description: 'Summarize the diff',
    subagent_type: 'general',
    prompt: 'Summarize the diff.',
    run_in_background: true,
  });
  yield taskStarted({
    task_id: 'task_bg2',
    tool_use_id: 'toolu_m',
    task_type: 'local_agent',
    description: 'Summarize the diff',
    subagent_type: 'general',
    is_backgrounded: true,
    prompt: 'Summarize the diff.',
  });
  yield toolResults(null, [['toolu_m', 'Async agent launched.']]);
  yield {
    type: 'system',
    subtype: 'task_notification',
    task_id: 'task_bg2',
    tool_use_id: 'toolu_m',
    status: 'completed',
    output_file: '',
    summary: 'The diff renames parse to parse_args.',
  };
  yield taskStarted({
    task_id: 'task_ambient',
    task_type: 'local_agent',
    description: 'memory',
    ambient: true,
  });
  yield taskStarted({ task_id: 'task_dream', task_type: 'dream', description: 'dream' });
  yield taskStarted({
    task_id: 'task_skip',
    task_type: 'local_bash',
    description: 'x',
    skip_transcript: true,
  });
  yield {
    type: 'system',
    subtype: 'background_tasks_changed',
    tasks: [
      { task_id: 'task_wf', task_type: 'local_workflow', description: 'Run the plan' },
      { task_id: 'task_shell', task_type: 'local_bash', description: 'Start the dev server' },
      { task_id: 'task_bg', task_type: 'local_agent', description: 'Watch the logs' },
    ],
  };
  yield assistantText('Started.');
  yield SUCCESS;
}

/**
 * A background subagent that Claude Code ends twice: with task_updated, then with its
 * notification, which carries its report.
 */
function* endedTwiceScenario() {
  yield taskStarted({
    task_id: 'task_e',
    tool_use_id: 'toolu_e',
    task_type: 'local_agent',
    is_backgrounded: true,
    prompt: 'Check.',
  });
  yield {
    type: 'system',
    subtype: 'task_updated',
    task_id: 'task_e',
    patch: { status: 'completed' },
  };
  yield {
    type: 'system',
    subtype: 'task_notification',
    task_id: 'task_e',
    tool_use_id: 'toolu_e',
    status: 'completed',
    output_file: '',
    summary: 'Checked.',
  };
  yield SUCCESS;
}

/** Resolves after `ms` milliseconds (at once for 0 or a value that is not a number). */
function pause(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** The phases of the `workflow` scenario, as Claude Code's workflow_phase rows. */
const FLOW_PHASES = [
  { type: 'workflow_phase', index: 1, title: 'plan-a' },
  { type: 'workflow_phase', index: 2, title: 'plan-b' },
];

/** A workflow_agent row as Claude Code 2.1.334 sends it; `phase` is 1 (plan-a) or 2 (plan-b). */
function flowAgent(index, phase, label, state, fields = {}) {
  return {
    type: 'workflow_agent',
    index,
    label,
    phaseIndex: phase,
    phaseTitle: phase === 1 ? 'plan-a' : 'plan-b',
    agentType: 'implementer',
    model: 'claude-opus-5-5',
    state,
    attempt: 1,
    ...fields,
  };
}

/**
 * A workflow that Claude starts from a Code Mode script, as Claude Code 2.1.334 sends it:
 * the inner Workflow call, background_tasks_changed before task_started, task_started
 * without is_backgrounded, one progress in the turn, and the rest after the turn's result:
 * a throttled update without rows, two updates with rows, then its end. `stepMs`
 * (MOCK_STEP_MS) spaces the steps after the turn. A step that finds the workflow stopped
 * (by `stopTask`) ends the scenario.
 */
async function* workflowScenario(liveJobs, stepMs) {
  const now = Date.now();
  const progress = (agents) => ({
    type: 'system',
    subtype: 'task_progress',
    task_id: 'task_flow',
    tool_use_id: 'toolu_cc_wf',
    description: 'Run the plans',
    usage: { total_tokens: 0, tool_uses: 0, duration_ms: 0 },
    workflow_progress: [...FLOW_PHASES, ...agents],
  });
  yield REQUESTING;
  yield toolUse('toolu_cc_wf', 'Workflow', { scriptPath: '/tmp/dev-kit/execute.js' });
  liveJobs.add('task_flow');
  yield {
    type: 'system',
    subtype: 'background_tasks_changed',
    tasks: [{ task_id: 'task_flow', task_type: 'local_workflow', description: 'Run the plans' }],
  };
  yield taskStarted({
    task_id: 'task_flow',
    tool_use_id: 'toolu_cc_wf',
    task_type: 'local_workflow',
    workflow_name: 'build-execute',
    description: 'Run the plans',
    prompt: 'Run the plans',
  });
  yield toolResults(null, [['toolu_cc_wf', 'Workflow launched in background. Task ID: task_flow']]);
  yield progress([
    flowAgent(1, 1, 'plan-a #1 implement', 'start', { queuedAt: now, startedAt: now }),
    flowAgent(2, 2, 'plan-b #1 implement', 'start', { queuedAt: now, startedAt: now }),
    flowAgent(3, 2, 'plan-b #2 implement', 'start', { queuedAt: now }),
  ]);
  yield assistantText('The workflow runs in the background.');
  yield SUCCESS;
  const steps = [
    [
      {
        type: 'system',
        subtype: 'task_progress',
        task_id: 'task_flow',
        tool_use_id: 'toolu_cc_wf',
        description: 'plan-a: plan-a #1 implement',
        last_tool_name: 'plan-a #1 implement',
        usage: { total_tokens: 0, tool_uses: 0, duration_ms: 0 },
        workflow_agent_tool_calls: [{ index: 1, toolName: 'Edit' }],
      },
    ],
    [
      progress([
        flowAgent(1, 1, 'plan-a #1 implement', 'progress', {
          queuedAt: now,
          startedAt: now,
          lastToolName: 'Edit',
        }),
        flowAgent(2, 2, 'plan-b #1 implement', 'progress', {
          queuedAt: now,
          startedAt: now,
          lastToolName: 'Bash',
        }),
        flowAgent(3, 2, 'plan-b #2 implement', 'start', { queuedAt: now }),
      ]),
    ],
    [
      progress([
        flowAgent(1, 1, 'plan-a #1 implement', 'done', {
          queuedAt: now,
          startedAt: now,
          tokens: 1200,
        }),
        flowAgent(2, 2, 'plan-b #1 implement', 'error', {
          queuedAt: now,
          startedAt: now,
          tokens: 300,
        }),
        flowAgent(3, 2, 'plan-b #2 implement', 'progress', {
          queuedAt: now,
          startedAt: now,
          lastToolName: 'Read',
        }),
      ]),
    ],
    [
      {
        type: 'system',
        subtype: 'task_updated',
        task_id: 'task_flow',
        patch: { status: 'completed', end_time: Date.now() },
      },
      {
        type: 'system',
        subtype: 'task_notification',
        task_id: 'task_flow',
        tool_use_id: 'toolu_cc_wf',
        status: 'completed',
        output_file: '',
        summary: 'Dynamic workflow "build-execute" completed',
      },
      { type: 'system', subtype: 'background_tasks_changed', tasks: [] },
    ],
  ];
  for (const [at, step] of steps.entries()) {
    await pause(stepMs);
    if (!liveJobs.has('task_flow')) {
      return;
    }
    if (at === steps.length - 1) {
      liveJobs.delete('task_flow');
    }
    yield* step;
  }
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
  /** The jobs and workflow scenarios' tasks that still run, which `stopTask` can stop. */
  const liveJobs = new Set();
  /**
   * Task notifications from stopTask, which the session reads before the scenario's next
   * message.
   */
  const notifications = [];
  let wakeNotification = null;
  let pendingMessage = null;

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
        case 'jobs':
          yield* jobsScenario(options.cwd, liveJobs);
          break;
        case 'ended twice':
          yield* endedTwiceScenario();
          break;
        case 'workflow':
          yield* workflowScenario(liveJobs, Number(options.env?.MOCK_STEP_MS ?? 0));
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
        case 'question': {
          const result = await options.canUseTool('AskUserQuestion', QUESTION_INPUT, {
            signal: new AbortController().signal,
          });
          yield assistantText(
            result.behavior === 'allow'
              ? `answers: ${JSON.stringify(result.updatedInput.answers)}`
              : 'denied',
          );
          yield SUCCESS;
          break;
        }
        case 'question_cancel': {
          // Calling canUseTool writes the request at once, so the abort cancels a request
          // that Tandem has seen.
          const controller = new AbortController();
          const pending = options.canUseTool('AskUserQuestion', QUESTION_INPUT, {
            signal: controller.signal,
          });
          controller.abort();
          const result = await pending;
          yield assistantText(result.behavior);
          yield SUCCESS;
          break;
        }
        case 'unprompted':
          // The turn ends. A background subagent goes on working, which is no turn. When it
          // finishes, Claude Code starts a turn of its own, which runs until it is interrupted.
          yield assistantText('Started.');
          yield SUCCESS;
          yield toolUse('toolu_w', 'Read', { file_path: `${options.cwd}/src/main.rs` }, 'toolu_bg');
          yield stream({ type: 'message_start', message: { id: 'msg_own' } });
          yield blockStart({ type: 'text', text: '' });
          yield assistantText('The background agent finished.');
          await interrupted();
          yield {
            type: 'result',
            subtype: 'error_during_execution',
            is_error: true,
            errors: ['interrupted'],
          };
          break;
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
        ...(options.env?.MOCK_CAPABILITIES
          ? { capabilities: options.env.MOCK_CAPABILITIES.split(',') }
          : {}),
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

  /**
   * The calls on one task, left out when MOCK_NO_TASK_CALLS is `1`, as from a Claude Code
   * that lacks them. `stopTask` stops one of the jobs scenario's live tasks and tells the
   * session, even between turns. `getTaskOutput` reads the jobs scenario's shell, as
   * Claude Code returns it: the last 8 KiB, escape sequences and all.
   */
  function taskCalls() {
    if (options.env?.MOCK_NO_TASK_CALLS === '1') {
      return {};
    }
    return {
      stopTask(id) {
        record.calls.push(['stopTask', id]);
        if (liveJobs.delete(id)) {
          // On a later turn of the event loop, so the reply to stop_job always comes first.
          setTimeout(() => {
            notifications.push({
              type: 'system',
              subtype: 'task_notification',
              task_id: id,
              status: 'stopped',
              output_file: '',
              summary: '',
            });
            wakeNotification?.();
          }, 0);
        }
        return Promise.resolve();
      },
      getTaskOutput(id) {
        record.calls.push(['getTaskOutput', id]);
        if (id === 'task_shell') {
          return Promise.resolve({
            output: '\u001b[32mVITE\u001b[0m ready on http://localhost:5173\n',
            total_bytes: 46,
            truncated: false,
          });
        }
        return Promise.reject(new Error(`No task found with ID: ${id}`));
      },
    };
  }

  const handle = {
    ...usageCalls(),
    ...taskCalls(),
    [Symbol.asyncIterator]() {
      return this;
    },
    next() {
      if (closed) {
        return Promise.resolve(done);
      }
      if (notifications.length > 0) {
        return Promise.resolve({ done: false, value: notifications.shift() });
      }
      // A notification can win the race; the scenario's message then waits for the next call.
      pendingMessage ??= messages.next();
      const message = pendingMessage;
      return new Promise((resolve, reject) => {
        let settled = false;
        const settle = (finish, value) => {
          if (!settled) {
            settled = true;
            wakeNotification = null;
            finish(value);
          }
        };
        // The scenario's message, or its failure, goes to the one call still waiting for it.
        const take = (finish) => (value) => {
          if (!settled && pendingMessage === message) {
            pendingMessage = null;
            settle(finish, value);
          }
        };
        message.then(take(resolve), take(reject));
        closedSignal.then((value) => settle(resolve, value));
        wakeNotification = () => settle(resolve, { done: false, value: notifications.shift() });
      });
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
