// The work Claude Code runs beside the conversation (subagents, background shells,
// workflows and other tasks), reduced from its task messages to the list Tandem shows.

/** The system message subtypes that carry tasks. */
export const JOB_MESSAGES = new Set([
  'task_started',
  'task_progress',
  'task_updated',
  'task_notification',
  'background_tasks_changed',
]);

/** Claude Code's own housekeeping, which Tandem leaves out. */
const INTERNAL_TYPES = new Set(['dream', 'auto_mode_scan', 'post_turn_memory']);
/** The task_updated statuses after which a task is gone. */
const ENDED = new Set(['completed', 'failed', 'killed']);

function text(value) {
  return typeof value === 'string' && value !== '' ? value : null;
}

function time(value) {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

/** What Tandem calls a task of `taskType`: `agent`, `shell`, `workflow` or `other`. */
export function jobKind(taskType, subagentType) {
  switch (taskType) {
    case 'local_agent':
      return 'agent';
    case 'local_bash':
      return 'shell';
    case 'local_workflow':
      return 'workflow';
    case undefined:
    case null:
      return text(subagentType) ? 'agent' : 'other';
    default:
      return 'other';
  }
}

/** Whether a workflow agent has started; otherwise it waits in the queue (Claude Code's rule). */
function agentStarted(row) {
  return row.startedAt !== undefined || row.queuedAt === undefined || (row.tokens ?? 0) > 0;
}

/**
 * A workflow's progress from its `workflow_progress` rows: its agents done (or skipped),
 * failed, queued and in all; its phases in order, each with its agents done (or skipped),
 * failed and in all, when Claude Code gives its agents phase numbers; and the agents
 * running now, with their agent type.
 */
export function workflowSummary(rows) {
  const summary = { done: 0, failed: 0, queued: 0, total: 0, phases: [], agents: [] };
  const titles = new Map();
  for (const row of rows) {
    if (row?.type === 'workflow_phase' && Number.isInteger(row.index)) {
      titles.set(row.index, text(row.title));
    }
  }
  const phased = rows.some(
    (row) => row?.type === 'workflow_agent' && Number.isInteger(row.phaseIndex),
  );
  /** The phases by number, made as their first agent comes. */
  const phases = new Map();
  for (const row of rows) {
    if (row?.type !== 'workflow_agent') {
      continue;
    }
    summary.total += 1;
    const phase = phased ? phaseOf(phases, titles, row) : null;
    if (phase) {
      phase.total += 1;
    }
    if (row.skipped === true || row.state === 'done') {
      summary.done += 1;
      if (phase) {
        phase.done += 1;
      }
    } else if (row.state === 'error') {
      summary.failed += 1;
      if (phase) {
        phase.failed += 1;
      }
    } else if (!agentStarted(row)) {
      summary.queued += 1;
    } else {
      summary.agents.push({
        label: text(row.label) ?? 'Agent',
        agent_type: text(row.agentType),
        started_ms: time(row.startedAt),
        last_tool: text(row.lastToolName),
      });
    }
  }
  summary.phases = [...phases.entries()]
    .sort(([a], [b]) => a - b)
    .map(([index, phase]) => ({ ...phase, title: phase.title ?? `Phase ${index}` }));
  return summary;
}

/**
 * The phase that counts the agent `row`: by its phase number (0 without one), titled by
 * its workflow_phase row, else by the agent's phase title. Claude Code's own workflow view
 * groups agents the same way.
 */
function phaseOf(phases, titles, row) {
  const index = Number.isInteger(row.phaseIndex) ? row.phaseIndex : 0;
  if (!phases.has(index)) {
    const title = titles.get(index) ?? text(row.phaseTitle);
    phases.set(index, { title, done: 0, failed: 0, total: 0 });
  }
  return phases.get(index);
}

export function createJobTracker({ now = Date.now } = {}) {
  /** The live jobs by task id, in the order they started. */
  const jobs = new Map();

  function started(message) {
    const id = text(message.task_id);
    if (
      id === null ||
      jobs.has(id) ||
      message.ambient === true ||
      message.skip_transcript === true ||
      INTERNAL_TYPES.has(message.task_type)
    ) {
      return false;
    }
    const kind = jobKind(message.task_type, message.subagent_type);
    jobs.set(id, {
      id,
      kind,
      description: text(message.description) ?? '',
      tool_use_id: text(message.tool_use_id),
      agent_type: text(message.subagent_type),
      // Claude Code's own rule: a task runs in the background unless it says it does not.
      // An Agent or Bash call's task starts with is_backgrounded false; a workflow's task,
      // and a monitor's or an MCP server's, has no such field and is background work from
      // the start, so it outlives the turn.
      background: message.is_backgrounded !== false,
      started_ms: now(),
      last_tool: null,
      summary: null,
      workflow:
        kind === 'workflow'
          ? {
              name: text(message.workflow_name),
              done: 0,
              failed: 0,
              queued: 0,
              total: 0,
              phases: [],
              agents: [],
            }
          : null,
    });
    return true;
  }

  function progressed(message) {
    const job = jobs.get(message.task_id);
    if (!job) {
      return false;
    }
    if (job.kind === 'workflow') {
      // Its description and last tool name describe its latest agent, not the workflow.
      if (!Array.isArray(message.workflow_progress)) {
        return false;
      }
      job.workflow = { name: job.workflow.name, ...workflowSummary(message.workflow_progress) };
      return true;
    }
    job.last_tool = text(message.last_tool_name) ?? job.last_tool;
    job.summary = text(message.summary) ?? job.summary;
    return true;
  }

  function updated(message) {
    const job = jobs.get(message.task_id);
    const patch = message.patch ?? {};
    if (!job) {
      return false;
    }
    if (ENDED.has(patch.status)) {
      return jobs.delete(job.id);
    }
    if (typeof patch.is_backgrounded === 'boolean') {
      job.background = patch.is_backgrounded;
    }
    job.description = text(patch.description) ?? job.description;
    return true;
  }

  /**
   * The live background tasks: the others are gone; a foreground job named here went to
   * the background. Claude Code sends it before the task_started of a task it adds, so a
   * task named here that is not known yet is left to its task_started.
   */
  function backgroundChanged(message) {
    if (!Array.isArray(message.tasks)) {
      return false;
    }
    const live = new Set(message.tasks.map((task) => task?.task_id));
    for (const job of [...jobs.values()]) {
      if (live.has(job.id)) {
        job.background = true;
      } else if (job.background) {
        jobs.delete(job.id);
      }
    }
    return true;
  }

  return {
    /** Applies a system message; true when the list may have changed. */
    handle(message) {
      switch (message?.subtype) {
        case 'task_started':
          return started(message);
        case 'task_progress':
          return progressed(message);
        case 'task_updated':
          return updated(message);
        case 'task_notification':
          return jobs.delete(message.task_id);
        case 'background_tasks_changed':
          return backgroundChanged(message);
        default:
          return false;
      }
    },
    /** The turn ended: a job that is not in the background ended with it. */
    endTurn() {
      let changed = false;
      for (const job of [...jobs.values()]) {
        if (!job.background) {
          changed = jobs.delete(job.id) || changed;
        }
      }
      return changed;
    },
    get(id) {
      return jobs.get(id) ?? null;
    },
    /** A copy of the live jobs, as the `jobs` event carries them. */
    list() {
      return structuredClone([...jobs.values()]);
    },
  };
}
