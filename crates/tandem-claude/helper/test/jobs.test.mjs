import { test } from 'node:test';
import assert from 'node:assert/strict';
import { JOB_MESSAGES, createJobTracker, jobKind, workflowSummary } from '../src/jobs.mjs';

/** A tracker whose clock always says 1000. */
function tracker() {
  return createJobTracker({ now: () => 1000 });
}

function started(fields = {}) {
  return {
    type: 'system',
    subtype: 'task_started',
    task_id: 'task_a',
    tool_use_id: 'toolu_a',
    description: 'Find callers',
    subagent_type: 'explorer',
    task_type: 'local_agent',
    is_backgrounded: false,
    prompt: 'Find the callers of parse.',
    ...fields,
  };
}

function progress(fields = {}) {
  return {
    type: 'system',
    subtype: 'task_progress',
    task_id: 'task_a',
    description: 'Find callers',
    ...fields,
  };
}

function updated(patch, taskId = 'task_a') {
  return { type: 'system', subtype: 'task_updated', task_id: taskId, patch };
}

function notification(taskId = 'task_a') {
  return {
    type: 'system',
    subtype: 'task_notification',
    task_id: taskId,
    status: 'completed',
    output_file: '',
    summary: 'Done.',
  };
}

function backgroundChanged(tasks) {
  return { type: 'system', subtype: 'background_tasks_changed', tasks };
}

function ids(jobs) {
  return jobs.list().map((job) => job.id);
}

/** The workflow rows of the mock's `jobs` scenario, with its clock at `now`. */
function scenarioRows(now) {
  return [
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
  ];
}

function workflowStarted() {
  return started({
    task_id: 'task_wf',
    tool_use_id: 'toolu_cc_wf',
    subagent_type: undefined,
    task_type: 'local_workflow',
    workflow_name: 'build-execute',
    description: 'Run the plan',
    // A workflow's task_started has no is_backgrounded.
    is_backgrounded: undefined,
  });
}

const ZERO = { done: 0, failed: 0, queued: 0, total: 0, phases: [], agents: [] };

test('the task subtypes are the ones that carry tasks', () => {
  assert.deepEqual(
    [...JOB_MESSAGES],
    [
      'task_started',
      'task_progress',
      'task_updated',
      'task_notification',
      'background_tasks_changed',
    ],
  );
});

test('task_started adds a job with every field, and only once', () => {
  const jobs = tracker();
  assert.equal(jobs.handle(started()), true);
  const expected = [
    {
      id: 'task_a',
      kind: 'agent',
      description: 'Find callers',
      tool_use_id: 'toolu_a',
      agent_type: 'explorer',
      background: false,
      started_ms: 1000,
      last_tool: null,
      summary: null,
      workflow: null,
    },
  ];
  assert.deepEqual(jobs.list(), expected);
  const again = started({ description: 'Something else', is_backgrounded: true });
  assert.equal(jobs.handle(again), false);
  assert.deepEqual(jobs.list(), expected);
});

test('task_started without a task id adds nothing', () => {
  const jobs = tracker();
  assert.equal(jobs.handle(started({ task_id: undefined })), false);
  assert.equal(jobs.handle(started({ task_id: '' })), false);
  assert.deepEqual(jobs.list(), []);
});

test("Claude Code's own tasks are left out", () => {
  const cases = [
    ['ambient', { ambient: true }],
    ['skip_transcript', { skip_transcript: true }],
    ['dream', { task_type: 'dream' }],
    ['auto_mode_scan', { task_type: 'auto_mode_scan' }],
    ['post_turn_memory', { task_type: 'post_turn_memory' }],
  ];
  for (const [name, fields] of cases) {
    const jobs = tracker();
    assert.equal(jobs.handle(started(fields)), false, name);
    assert.deepEqual(jobs.list(), [], name);
  }
});

test('jobKind names each task type as Tandem shows it', () => {
  const cases = [
    ['local_agent', undefined, 'agent'],
    ['local_bash', undefined, 'shell'],
    ['local_workflow', undefined, 'workflow'],
    ['monitor_mcp', undefined, 'other'],
    ['mcp_task', undefined, 'other'],
    ['remote_agent', undefined, 'other'],
    ['in_process_teammate', undefined, 'other'],
    [undefined, 'explorer', 'agent'],
    [null, 'explorer', 'agent'],
    [undefined, undefined, 'other'],
    [undefined, '', 'other'],
  ];
  for (const [taskType, subagentType, kind] of cases) {
    assert.equal(jobKind(taskType, subagentType), kind, `${taskType} / ${subagentType}`);
  }
});

test('task_progress sets the last tool and summary; a later one without them keeps them', () => {
  const jobs = tracker();
  jobs.handle(started());
  assert.equal(jobs.handle(progress({ last_tool_name: 'Grep' })), true);
  assert.equal(jobs.get('task_a').last_tool, 'Grep');
  assert.equal(jobs.get('task_a').summary, null);
  assert.equal(jobs.handle(progress({ summary: 'Reading the parser' })), true);
  assert.equal(jobs.get('task_a').last_tool, 'Grep');
  assert.equal(jobs.get('task_a').summary, 'Reading the parser');
  assert.equal(jobs.handle(progress({ last_tool_name: '', summary: '' })), true);
  assert.equal(jobs.get('task_a').last_tool, 'Grep');
  assert.equal(jobs.get('task_a').summary, 'Reading the parser');
});

test('task_progress for an unknown task changes nothing', () => {
  const jobs = tracker();
  jobs.handle(started());
  const before = jobs.list();
  assert.equal(jobs.handle(progress({ task_id: 'task_other', last_tool_name: 'Grep' })), false);
  assert.deepEqual(jobs.list(), before);
});

test("a workflow's progress rows give its summary", () => {
  const jobs = tracker();
  assert.equal(jobs.handle(workflowStarted()), true);
  const job = jobs.get('task_wf');
  assert.equal(job.kind, 'workflow');
  assert.equal(job.background, true);
  assert.equal(job.tool_use_id, 'toolu_cc_wf');
  assert.equal(job.agent_type, null);
  assert.deepEqual(job.workflow, { name: 'build-execute', ...ZERO });
  const message = progress({
    task_id: 'task_wf',
    description: 'plan: plan #2 implement',
    last_tool_name: 'plan #2 implement',
    workflow_progress: scenarioRows(100000),
  });
  assert.equal(jobs.handle(message), true);
  assert.deepEqual(jobs.get('task_wf').workflow, {
    name: 'build-execute',
    done: 1,
    failed: 1,
    queued: 1,
    total: 4,
    phases: [{ title: 'plan', done: 1, failed: 1, total: 4 }],
    agents: [
      {
        label: 'plan #2 implement',
        agent_type: 'implementer',
        started_ms: 70000,
        last_tool: 'Edit',
      },
    ],
  });
  assert.equal(jobs.get('task_wf').last_tool, null);
  assert.equal(jobs.get('task_wf').description, 'Run the plan');
});

test('a workflow progress without rows keeps the last summary', () => {
  const jobs = tracker();
  jobs.handle(workflowStarted());
  jobs.handle(progress({ task_id: 'task_wf', workflow_progress: scenarioRows(100000) }));
  const before = jobs.list();
  const throttled = progress({
    task_id: 'task_wf',
    last_tool_name: 'plan #3 implement',
    workflow_agent_tool_calls: [{ index: 2, toolName: 'Read' }],
  });
  assert.equal(jobs.handle(throttled), false);
  const notRows = progress({ task_id: 'task_wf', workflow_progress: { rows: [] } });
  assert.equal(jobs.handle(notRows), false);
  assert.deepEqual(jobs.list(), before);
  assert.equal(jobs.get('task_wf').last_tool, null);
});

test('a workflow summary counts skipped agents as done', () => {
  const summary = workflowSummary([
    { type: 'workflow_agent', label: 'a', state: 'start', skipped: true, queuedAt: 1 },
  ]);
  assert.deepEqual(summary, { done: 1, failed: 0, queued: 0, total: 1, phases: [], agents: [] });
});

test('a workflow agent that was never queued is running', () => {
  const summary = workflowSummary([{ type: 'workflow_agent', label: 'a', state: 'start' }]);
  assert.deepEqual(summary, {
    done: 0,
    failed: 0,
    queued: 0,
    total: 1,
    phases: [],
    agents: [{ label: 'a', agent_type: null, started_ms: null, last_tool: null }],
  });
});

test('a queued workflow agent that has used tokens is running', () => {
  const summary = workflowSummary([
    { type: 'workflow_agent', label: 'a', state: 'progress', queuedAt: 5, tokens: 5 },
  ]);
  assert.equal(summary.queued, 0);
  assert.deepEqual(summary.agents, [
    { label: 'a', agent_type: null, started_ms: null, last_tool: null },
  ]);
});

test('workflow log and phase rows are not agents', () => {
  const summary = workflowSummary([
    { type: 'workflow_phase', index: 0, title: 'plan', kind: 'sequential' },
    { type: 'workflow_log', message: 'started' },
    null,
  ]);
  assert.deepEqual(summary, ZERO);
});

test('a workflow agent without a label is called Agent', () => {
  const summary = workflowSummary([{ type: 'workflow_agent', state: 'start', startedAt: 7 }]);
  assert.deepEqual(summary.agents, [
    { label: 'Agent', agent_type: null, started_ms: 7, last_tool: null },
  ]);
});

test('a workflow agent whose start is not a number has no start time', () => {
  const summary = workflowSummary([
    { type: 'workflow_agent', label: 'a', state: 'start', startedAt: '2026-12-03T10:00:00Z' },
  ]);
  assert.deepEqual(summary.agents, [
    { label: 'a', agent_type: null, started_ms: null, last_tool: null },
  ]);
});

test("a workflow's agents are counted by phase, in phase order", () => {
  const agent = (phaseIndex, state, fields = {}) => ({
    type: 'workflow_agent',
    label: 'a',
    phaseIndex,
    state,
    startedAt: 5,
    ...fields,
  });
  const summary = workflowSummary([
    { type: 'workflow_phase', index: 2, title: 'review' },
    { type: 'workflow_phase', index: 1, title: 'implement' },
    agent(2, 'done'),
    agent(1, 'error'),
    agent(2, 'start', { startedAt: undefined, queuedAt: 4 }),
    agent(1, 'progress'),
    agent(2, 'start', { skipped: true }),
  ]);
  assert.deepEqual(summary.phases, [
    { title: 'implement', done: 0, failed: 1, total: 2 },
    { title: 'review', done: 2, failed: 0, total: 3 },
  ]);
  assert.deepEqual([summary.done, summary.failed, summary.queued, summary.total], [2, 1, 1, 5]);
});

test("a phase without a phase row takes its agents' phase title, else its number", () => {
  const summary = workflowSummary([
    { type: 'workflow_phase', index: 1, title: '' },
    { type: 'workflow_agent', label: 'a', phaseIndex: 1, phaseTitle: 'build', state: 'done' },
    { type: 'workflow_agent', label: 'b', phaseIndex: 3, state: 'done' },
    { type: 'workflow_agent', label: 'c', state: 'done' },
  ]);
  assert.deepEqual(
    summary.phases.map((phase) => phase.title),
    ['Phase 0', 'build', 'Phase 3'],
  );
});

test('a workflow whose agents have no phase numbers has no phases', () => {
  const summary = workflowSummary([
    { type: 'workflow_phase', index: 0, title: 'plan' },
    { type: 'workflow_agent', label: 'a', phaseTitle: 'plan', state: 'done' },
    { type: 'workflow_agent', label: 'b', phaseIndex: '1', state: 'done' },
  ]);
  assert.deepEqual(summary.phases, []);
  assert.equal(summary.done, 2);
});

test('a workflow agent whose type is not a string has none', () => {
  const summary = workflowSummary([
    { type: 'workflow_agent', label: 'a', state: 'start', agentType: 7 },
    { type: 'workflow_agent', label: 'b', state: 'start', agentType: '' },
  ]);
  assert.deepEqual(
    summary.agents.map((agent) => agent.agent_type),
    [null, null],
  );
});

test('a workflow without agents is all zeros', () => {
  assert.deepEqual(workflowSummary([]), ZERO);
});

test('task_updated removes a job that ended', () => {
  const cases = ['completed', 'failed', 'killed'];
  for (const status of cases) {
    const jobs = tracker();
    jobs.handle(started());
    assert.equal(jobs.handle(updated({ status })), true, status);
    assert.deepEqual(jobs.list(), [], status);
  }
});

test('task_updated keeps a paused job and applies the background flag and description', () => {
  const jobs = tracker();
  jobs.handle(started());
  assert.equal(jobs.handle(updated({ status: 'paused' })), true);
  assert.deepEqual(ids(jobs), ['task_a']);
  assert.equal(jobs.handle(updated({ is_backgrounded: true })), true);
  assert.equal(jobs.get('task_a').background, true);
  assert.equal(jobs.handle(updated({ description: 'Find every caller' })), true);
  assert.equal(jobs.get('task_a').description, 'Find every caller');
  assert.equal(jobs.handle(updated({ status: 'running' })), true);
  assert.equal(jobs.get('task_a').description, 'Find every caller');
  assert.equal(jobs.get('task_a').background, true);
});

test('task_updated for an unknown task changes nothing', () => {
  const jobs = tracker();
  jobs.handle(started());
  assert.equal(jobs.handle(updated({ status: 'completed' }, 'task_other')), false);
  assert.deepEqual(ids(jobs), ['task_a']);
});

test('task_notification removes the job', () => {
  const jobs = tracker();
  jobs.handle(started());
  jobs.handle(started({ task_id: 'task_b' }));
  assert.equal(jobs.handle(notification('task_a')), true);
  assert.deepEqual(ids(jobs), ['task_b']);
  assert.equal(jobs.handle(notification('task_a')), false);
  assert.equal(jobs.handle(notification('task_unknown')), false);
  assert.deepEqual(ids(jobs), ['task_b']);
});

test('background_tasks_changed is the whole set of background jobs', () => {
  const jobs = tracker();
  jobs.handle(started({ task_id: 'task_fg' }));
  jobs.handle(started({ task_id: 'task_moved' }));
  jobs.handle(started({ task_id: 'task_bg', is_backgrounded: true }));
  jobs.handle(started({ task_id: 'task_gone', is_backgrounded: true }));
  const message = backgroundChanged([
    { task_id: 'task_bg', task_type: 'local_agent', description: 'Find callers' },
    { task_id: 'task_moved', task_type: 'local_agent', description: 'Find callers' },
  ]);
  assert.equal(jobs.handle(message), true);
  assert.deepEqual(ids(jobs), ['task_fg', 'task_moved', 'task_bg']);
  assert.equal(jobs.get('task_fg').background, false);
  assert.equal(jobs.get('task_moved').background, true);
  assert.equal(jobs.get('task_bg').background, true);
});

test('background_tasks_changed without a task list changes nothing', () => {
  const jobs = tracker();
  jobs.handle(started({ is_backgrounded: true }));
  const before = jobs.list();
  assert.equal(jobs.handle(backgroundChanged(undefined)), false);
  assert.equal(jobs.handle(backgroundChanged({ task_a: {} })), false);
  assert.deepEqual(jobs.list(), before);
});

test('other system messages change nothing', () => {
  const jobs = tracker();
  assert.equal(jobs.handle({ type: 'system', subtype: 'status', status: 'requesting' }), false);
  assert.equal(jobs.handle(null), false);
  assert.deepEqual(jobs.list(), []);
});

test('the end of a turn removes the foreground jobs only', () => {
  const jobs = tracker();
  jobs.handle(started({ task_id: 'task_fg' }));
  jobs.handle(started({ task_id: 'task_bg', is_backgrounded: true }));
  assert.equal(jobs.endTurn(), true);
  assert.deepEqual(ids(jobs), ['task_bg']);
  assert.equal(jobs.endTurn(), false);
  assert.deepEqual(ids(jobs), ['task_bg']);
});

test('list returns copies: changing one does not change the tracker', () => {
  const jobs = tracker();
  jobs.handle(workflowStarted());
  const list = jobs.list();
  list[0].description = 'changed';
  list[0].workflow.agents.push({ label: 'x', started_ms: null, last_tool: null });
  list.push({ id: 'task_x' });
  assert.deepEqual(ids(jobs), ['task_wf']);
  assert.equal(jobs.list()[0].description, 'Run the plan');
  assert.deepEqual(jobs.list()[0].workflow.agents, []);
});

test('a task runs in the background unless it says is_backgrounded false', () => {
  // (is_backgrounded in task_started, background)
  const cases = [
    [false, false],
    [true, true],
    [undefined, true],
    [null, true],
    ['yes', true],
  ];
  for (const [flag, background] of cases) {
    const jobs = tracker();
    jobs.handle(started({ is_backgrounded: flag }));
    assert.equal(jobs.get('task_a').background, background, String(flag));
  }
});

test('a workflow started from a script stays after the turn until it ends', () => {
  const jobs = tracker();
  const live = backgroundChanged([
    { task_id: 'task_wf', task_type: 'local_workflow', description: 'Run the plan' },
  ]);
  const rows = (state, fields = {}) => [
    {
      type: 'workflow_agent',
      index: 1,
      label: 'probe one',
      phaseIndex: 1,
      phaseTitle: 'probe',
      state,
      queuedAt: 10,
      startedAt: 20,
      ...fields,
    },
  ];
  // Claude Code names the workflow before its task_started.
  jobs.handle(live);
  assert.deepEqual(ids(jobs), []);
  assert.equal(jobs.handle(workflowStarted()), true);
  assert.equal(jobs.get('task_wf').background, true);
  assert.equal(jobs.handle(progress({ task_id: 'task_wf', workflow_progress: rows('start') })), true);
  assert.equal(jobs.endTurn(), false);
  assert.deepEqual(ids(jobs), ['task_wf']);
  const done = progress({ task_id: 'task_wf', workflow_progress: rows('done', { tokens: 50 }) });
  assert.equal(jobs.handle(done), true);
  assert.equal(jobs.get('task_wf').workflow.done, 1);
  jobs.handle(live);
  assert.deepEqual(ids(jobs), ['task_wf']);
  assert.equal(jobs.handle(updated({ status: 'completed', end_time: 30 }, 'task_wf')), true);
  assert.deepEqual(ids(jobs), []);
  assert.equal(jobs.handle(notification('task_wf')), false);
  jobs.handle(backgroundChanged([]));
  assert.deepEqual(ids(jobs), []);
});

test('a workflow that background_tasks_changed leaves out is gone', () => {
  const jobs = tracker();
  jobs.handle(workflowStarted());
  assert.equal(jobs.handle(backgroundChanged([])), true);
  assert.deepEqual(ids(jobs), []);
});

test('get answers null for an unknown job', () => {
  assert.equal(tracker().get('task_unknown'), null);
});
