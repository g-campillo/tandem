// What Claude is doing, for the transcript: a short label per tool call ("read src/cli.rs"),
// the call's input in a shape per tool, and the text of its result.

import path from 'node:path';

const MAX_LABEL = 200;
/** The longest string of a tool call's detail. */
const MAX_DETAIL_CHARS = 20_000;
/** The most edits or todos a detail lists. */
const MAX_DETAIL_ENTRIES = 100;
/** Output up to this length is kept whole; longer output keeps its start and end. */
const MAX_OUTPUT_CHARS = 16_000;
const OUTPUT_HEAD_CHARS = 8000;
const OUTPUT_TAIL_CHARS = 4000;
const TANDEM_TOOL_PREFIX = 'mcp__tandem__';
const MCP_TOOL = /^mcp__(.+?)__(.+)$/;

function isHighSurrogate(code) {
  return code >= 0xd800 && code <= 0xdbff;
}

function isLowSurrogate(code) {
  return code >= 0xdc00 && code <= 0xdfff;
}

/** The first `max` UTF-16 units of `text`, never ending inside a surrogate pair. */
export function head(text, max) {
  if (text.length <= max) {
    return text;
  }
  const start = text.slice(0, max);
  return isHighSurrogate(start.charCodeAt(start.length - 1)) ? start.slice(0, -1) : start;
}

/** The last `max` UTF-16 units of `text`, never starting inside a surrogate pair. */
function tail(text, max) {
  if (text.length <= max) {
    return text;
  }
  const end = text.slice(text.length - max);
  return isLowSurrogate(end.charCodeAt(0)) ? end.slice(1) : end;
}

function cut(text) {
  return head(text, MAX_LABEL);
}

function shownPath(file, cwd) {
  if (typeof file !== 'string') {
    return '';
  }
  if (cwd && path.isAbsolute(file)) {
    const relative = path.relative(cwd, file);
    const outside =
      relative === '..' || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative);
    if (relative !== '' && !outside) {
      return relative;
    }
  }
  return file;
}

function text(value) {
  return typeof value === 'string' ? value : '';
}

function textOrNull(value) {
  return typeof value === 'string' ? value : null;
}

function wholeOrNull(value) {
  return Number.isSafeInteger(value) ? value : null;
}

/** Returns `{ kind, label }` for a tool call, or `null` when nothing should be shown. */
export function activityFor(tool, input, cwd) {
  const args = input ?? {};
  switch (tool) {
    case 'Read':
      return { kind: 'read', label: cut(shownPath(args.file_path, cwd)) };
    case 'Grep':
      return { kind: 'search', label: cut(`"${text(args.pattern)}"`) };
    case 'Glob':
      return { kind: 'search', label: cut(text(args.pattern)) };
    case 'WebSearch':
      return { kind: 'web_search', label: cut(text(args.query)) };
    case 'WebFetch':
      return { kind: 'web_fetch', label: cut(text(args.url)) };
    case 'Bash':
      return { kind: 'command', label: cut(text(args.command)) };
    case 'Edit':
    case 'Write':
      return { kind: 'edit', label: cut(shownPath(args.file_path, cwd)) };
    case 'NotebookEdit':
      return { kind: 'edit', label: cut(shownPath(args.notebook_path, cwd)) };
    default:
      break;
  }
  if (tool.startsWith(TANDEM_TOOL_PREFIX)) {
    return null;
  }
  const mcp = MCP_TOOL.exec(tool);
  if (mcp) {
    return { kind: 'tool', label: cut(`${mcp[1]}: ${mcp[2]}`) };
  }
  return { kind: 'tool', label: cut(tool) };
}

/**
 * Builds a detail: `fill(capped)` returns the fields, with every string passed through
 * `capped`. A string over 20 000 characters, or a list over 100 entries, is cut and the
 * detail gets `truncated: true`.
 */
function capped(type, fill) {
  let truncated = false;
  const helpers = {
    string(value) {
      const whole = text(value);
      const kept = head(whole, MAX_DETAIL_CHARS);
      truncated ||= kept.length < whole.length;
      return kept;
    },
    optional(value) {
      return typeof value === 'string' ? helpers.string(value) : null;
    },
    list(value) {
      const entries = Array.isArray(value) ? value : [];
      truncated ||= entries.length > MAX_DETAIL_ENTRIES;
      return entries.slice(0, MAX_DETAIL_ENTRIES);
    },
  };
  const detail = { type, ...fill(helpers) };
  return truncated ? { ...detail, truncated: true } : detail;
}

function shownOptionalPath(file, cwd) {
  return typeof file === 'string' ? shownPath(file, cwd) : null;
}

function inputJson(input) {
  try {
    return JSON.stringify(input ?? {}) ?? '{}';
  } catch {
    return '{}';
  }
}

/** AskUserQuestion's input without its options' previews. */
function withoutPreviews(input) {
  const questions = Array.isArray(input.questions) ? input.questions : [];
  return {
    ...input,
    questions: questions.map((question) => ({
      ...question,
      options: (Array.isArray(question?.options) ? question.options : []).map((option) => {
        const { preview: _preview, ...rest } = option ?? {};
        return rest;
      }),
    })),
  };
}

/**
 * The input of a tool call in a shape per tool (`type` names the shape), for the
 * transcript; `null` for Tandem's own tools. Paths inside the project are relative.
 */
export function toolDetail(tool, input, cwd) {
  const args = input ?? {};
  switch (tool) {
    case 'Bash':
      return capped('bash', (c) => ({
        command: c.string(args.command),
        description: c.optional(args.description),
      }));
    case 'Edit':
      return capped('edit', (c) => ({
        path: c.string(shownPath(args.file_path, cwd)),
        old: c.string(args.old_string),
        new: c.string(args.new_string),
        replace_all: args.replace_all === true,
      }));
    case 'MultiEdit':
      return capped('multi_edit', (c) => ({
        path: c.string(shownPath(args.file_path, cwd)),
        edits: c.list(args.edits).map((edit) => ({
          old: c.string(edit?.old_string),
          new: c.string(edit?.new_string),
        })),
      }));
    case 'Write':
      return capped('write', (c) => ({
        path: c.string(shownPath(args.file_path, cwd)),
        content: c.string(args.content),
      }));
    case 'Read':
      return capped('read', (c) => ({
        path: c.string(shownPath(args.file_path, cwd)),
        offset: wholeOrNull(args.offset),
        limit: wholeOrNull(args.limit),
      }));
    case 'Grep':
      return capped('grep', (c) => ({
        pattern: c.string(args.pattern),
        path: c.optional(shownOptionalPath(args.path, cwd)),
        glob: c.optional(textOrNull(args.glob)),
      }));
    case 'Glob':
      return capped('glob', (c) => ({
        pattern: c.string(args.pattern),
        path: c.optional(shownOptionalPath(args.path, cwd)),
      }));
    case 'WebSearch':
      return capped('web_search', (c) => ({ query: c.string(args.query) }));
    case 'WebFetch':
      return capped('web_fetch', (c) => ({
        url: c.string(args.url),
        prompt: c.optional(args.prompt),
      }));
    case 'TodoWrite':
      return capped('todo_write', (c) => ({
        todos: c.list(args.todos).map((todo) => ({
          content: c.string(todo?.content),
          status: c.string(todo?.status),
        })),
      }));
    case 'Task':
    case 'Agent':
      return capped('agent', (c) => ({
        description: c.string(args.description),
        subagent_type: c.optional(args.subagent_type),
      }));
    case 'AskUserQuestion':
      // The previews are whole HTML fragments: the question dialog shows them, the
      // transcript does not.
      return capped('other', (c) => ({ json: c.string(inputJson(withoutPreviews(args))) }));
    default:
      break;
  }
  if (tool.startsWith(TANDEM_TOOL_PREFIX)) {
    return null;
  }
  return capped('other', (c) => ({ json: c.string(inputJson(input)) }));
}

/** The text of a `tool_result` block's content: text blocks joined, other blocks named. */
function resultText(content) {
  if (typeof content === 'string') {
    return content;
  }
  if (!Array.isArray(content)) {
    return '';
  }
  return content
    .map((block) => {
      if (block?.type === 'text') {
        return text(block.text);
      }
      return `[${typeof block?.type === 'string' ? block.type : 'content'}]`;
    })
    .join('\n');
}

function plural(count, word) {
  return `${count} ${word}${count === 1 ? '' : 's'}`;
}

/**
 * Keeps the first 8 000 and the last 4 000 characters of a long text, cut at line breaks
 * when it has them, with a marker saying how much was left out.
 */
function shortened(whole) {
  const headEnd = whole.lastIndexOf('\n', OUTPUT_HEAD_CHARS);
  const tailBreak = whole.indexOf('\n', whole.length - OUTPUT_TAIL_CHARS - 1);
  if (headEnd > 0 && tailBreak > headEnd && tailBreak < whole.length - 1) {
    const omitted = whole.slice(headEnd + 1, tailBreak).split('\n').length;
    return `${whole.slice(0, headEnd)}\n… ${plural(omitted, 'line')} omitted …\n${whole.slice(tailBreak + 1)}`;
  }
  const start = head(whole, OUTPUT_HEAD_CHARS);
  const end = tail(whole, OUTPUT_TAIL_CHARS);
  const omitted = whole.length - start.length - end.length;
  return `${start}\n… ${plural(omitted, 'character')} omitted …\n${end}`;
}

/** `{ output, truncated }` for the content of a `tool_result` block. */
export function toolOutput(content) {
  const whole = resultText(content);
  if (whole.length <= MAX_OUTPUT_CHARS) {
    return { output: whole, truncated: false };
  }
  return { output: shortened(whole), truncated: true };
}
