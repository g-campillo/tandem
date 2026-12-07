import { test } from 'node:test';
import assert from 'node:assert/strict';
import { activityFor, toolDetail, toolOutput } from '../src/activity.mjs';
import { QUESTION_INPUT } from './support/mock-sdk.mjs';

const cwd = '/work/project';

test('Read shows the path', () => {
  assert.deepEqual(activityFor('Read', { file_path: '/work/project/src/cli.rs' }, cwd), {
    kind: 'read',
    label: 'src/cli.rs',
  });
});

test('paths outside the project are shown as given', () => {
  assert.deepEqual(activityFor('Read', { file_path: '/etc/hosts' }, cwd), {
    kind: 'read',
    label: '/etc/hosts',
  });
  assert.deepEqual(activityFor('Read', { file_path: '/work/project-other/a.rs' }, cwd), {
    kind: 'read',
    label: '/work/project-other/a.rs',
  });
  assert.deepEqual(activityFor('Read', { file_path: 'src/relative.rs' }, cwd), {
    kind: 'read',
    label: 'src/relative.rs',
  });
});

test('the project folder itself is shown as given', () => {
  assert.deepEqual(activityFor('Read', { file_path: '/work/project' }, cwd), {
    kind: 'read',
    label: '/work/project',
  });
});

test('Grep shows the pattern in double quotes', () => {
  assert.deepEqual(activityFor('Grep', { pattern: 'clap bool flag', path: 'src' }, cwd), {
    kind: 'search',
    label: '"clap bool flag"',
  });
});

test('Glob shows the pattern', () => {
  assert.deepEqual(activityFor('Glob', { pattern: 'src/**/*.rs' }, cwd), {
    kind: 'search',
    label: 'src/**/*.rs',
  });
});

test('WebSearch shows the query', () => {
  assert.deepEqual(activityFor('WebSearch', { query: 'clap derive flags' }, cwd), {
    kind: 'web_search',
    label: 'clap derive flags',
  });
});

test('WebFetch shows the URL', () => {
  assert.deepEqual(
    activityFor('WebFetch', { url: 'https://docs.rs/clap', prompt: 'summarise' }, cwd),
    { kind: 'web_fetch', label: 'https://docs.rs/clap' },
  );
});

test('Bash shows the command', () => {
  assert.deepEqual(activityFor('Bash', { command: 'cargo test', description: 'Run tests' }, cwd), {
    kind: 'command',
    label: 'cargo test',
  });
});

test('edit tools show the path', () => {
  assert.deepEqual(activityFor('Edit', { file_path: '/work/project/src/main.rs' }, cwd), {
    kind: 'edit',
    label: 'src/main.rs',
  });
  assert.deepEqual(activityFor('Write', { file_path: '/work/project/tests/cli.rs' }, cwd), {
    kind: 'edit',
    label: 'tests/cli.rs',
  });
  assert.deepEqual(
    activityFor('NotebookEdit', { notebook_path: '/work/project/notes/a.ipynb' }, cwd),
    { kind: 'edit', label: 'notes/a.ipynb' },
  );
});

test('Tandem tools show nothing', () => {
  assert.equal(activityFor('mcp__tandem__propose_plan', { goal: 'g' }, cwd), null);
  assert.equal(activityFor('mcp__tandem__show_step', { step: 1 }, cwd), null);
});

test('other MCP tools show the server and tool', () => {
  assert.deepEqual(activityFor('mcp__brain__brain_search', { query: 'x' }, cwd), {
    kind: 'tool',
    label: 'brain: brain_search',
  });
});

test('any other tool shows its name', () => {
  assert.deepEqual(activityFor('TodoWrite', { todos: [] }, cwd), {
    kind: 'tool',
    label: 'TodoWrite',
  });
  assert.deepEqual(activityFor('Agent', {}, cwd), { kind: 'tool', label: 'Agent' });
});

test('missing input fields give an empty label', () => {
  assert.deepEqual(activityFor('Read', {}, cwd), { kind: 'read', label: '' });
  assert.deepEqual(activityFor('Bash', undefined, cwd), { kind: 'command', label: '' });
});

test('labels are cut to 200 characters', () => {
  const command = `echo ${'x'.repeat(300)}`;
  const { label } = activityFor('Bash', { command }, cwd);
  assert.equal(label.length, 200);
  assert.equal(label, command.slice(0, 200));
  const exact = 'y'.repeat(200);
  assert.equal(activityFor('Bash', { command: exact }, cwd).label, exact);
});

test('truncation never splits a surrogate pair', () => {
  const command = `${'x'.repeat(199)}🙂tail`;
  const { label } = activityFor('Bash', { command }, cwd);
  assert.ok([...label].length <= 200);
  assert.ok(label.length <= 200);
  assert.equal(label.isWellFormed(), true);
});

// --- tool details --------------------------------------------------------------------------

test('Bash detail has the command and its description', () => {
  assert.deepEqual(toolDetail('Bash', { command: 'cargo test', description: 'Run tests' }, cwd), {
    type: 'bash',
    command: 'cargo test',
    description: 'Run tests',
  });
  assert.deepEqual(toolDetail('Bash', { command: 'ls' }, cwd), {
    type: 'bash',
    command: 'ls',
    description: null,
  });
});

test('Edit detail has the project-relative path and both texts', () => {
  assert.deepEqual(
    toolDetail(
      'Edit',
      { file_path: '/work/project/src/main.rs', old_string: 'a', new_string: 'b', replace_all: true },
      cwd,
    ),
    { type: 'edit', path: 'src/main.rs', old: 'a', new: 'b', replace_all: true },
  );
  assert.deepEqual(toolDetail('Edit', { file_path: '/etc/hosts' }, cwd), {
    type: 'edit',
    path: '/etc/hosts',
    old: '',
    new: '',
    replace_all: false,
  });
});

test('MultiEdit detail lists each edit', () => {
  assert.deepEqual(
    toolDetail(
      'MultiEdit',
      {
        file_path: '/work/project/a.rs',
        edits: [
          { old_string: 'x', new_string: 'y' },
          { old_string: 'p', new_string: 'q', replace_all: true },
        ],
      },
      cwd,
    ),
    {
      type: 'multi_edit',
      path: 'a.rs',
      edits: [
        { old: 'x', new: 'y' },
        { old: 'p', new: 'q' },
      ],
    },
  );
});

test('Write detail has the path and content', () => {
  assert.deepEqual(
    toolDetail('Write', { file_path: '/work/project/tests/cli.rs', content: 'fn main() {}\n' }, cwd),
    { type: 'write', path: 'tests/cli.rs', content: 'fn main() {}\n' },
  );
});

test('Read detail has the path and the line window', () => {
  assert.deepEqual(
    toolDetail('Read', { file_path: '/work/project/src/cli.rs', offset: 10, limit: 40 }, cwd),
    { type: 'read', path: 'src/cli.rs', offset: 10, limit: 40 },
  );
  assert.deepEqual(toolDetail('Read', { file_path: '/work/project/src/cli.rs' }, cwd), {
    type: 'read',
    path: 'src/cli.rs',
    offset: null,
    limit: null,
  });
  assert.deepEqual(
    toolDetail('Read', { file_path: '/work/project/a', offset: 1.5, limit: '40' }, cwd),
    { type: 'read', path: 'a', offset: null, limit: null },
    'only whole numbers',
  );
});

test('Grep and Glob details have the pattern and where they look', () => {
  assert.deepEqual(
    toolDetail('Grep', { pattern: 'fn main', path: '/work/project/src', glob: '*.rs' }, cwd),
    { type: 'grep', pattern: 'fn main', path: 'src', glob: '*.rs' },
  );
  assert.deepEqual(toolDetail('Grep', { pattern: 'x' }, cwd), {
    type: 'grep',
    pattern: 'x',
    path: null,
    glob: null,
  });
  assert.deepEqual(toolDetail('Glob', { pattern: '**/*.rs', path: '/work/project/src' }, cwd), {
    type: 'glob',
    pattern: '**/*.rs',
    path: 'src',
  });
});

test('web details have the query, or the URL and prompt', () => {
  assert.deepEqual(toolDetail('WebSearch', { query: 'clap derive' }, cwd), {
    type: 'web_search',
    query: 'clap derive',
  });
  assert.deepEqual(
    toolDetail('WebFetch', { url: 'https://docs.rs/clap', prompt: 'summarise' }, cwd),
    { type: 'web_fetch', url: 'https://docs.rs/clap', prompt: 'summarise' },
  );
});

test('TodoWrite detail lists each todo and its status', () => {
  assert.deepEqual(
    toolDetail(
      'TodoWrite',
      {
        todos: [
          { content: 'Add the flag', status: 'completed', activeForm: 'Adding the flag' },
          { content: 'Run tests', status: 'in_progress' },
        ],
      },
      cwd,
    ),
    {
      type: 'todo_write',
      todos: [
        { content: 'Add the flag', status: 'completed' },
        { content: 'Run tests', status: 'in_progress' },
      ],
    },
  );
});

test('Task and Agent details have the description and agent type', () => {
  for (const tool of ['Task', 'Agent']) {
    assert.deepEqual(
      toolDetail(tool, { description: 'Find callers', subagent_type: 'explorer', prompt: 'p' }, cwd),
      { type: 'agent', description: 'Find callers', subagent_type: 'explorer' },
    );
  }
});

test('any other tool shows its input as JSON', () => {
  assert.deepEqual(toolDetail('mcp__brain__brain_search', { query: 'x', k: 3 }, cwd), {
    type: 'other',
    json: '{"query":"x","k":3}',
  });
  assert.deepEqual(toolDetail('NotebookEdit', undefined, cwd), { type: 'other', json: '{}' });
});

test("AskUserQuestion's detail leaves out the previews", () => {
  const detail = toolDetail('AskUserQuestion', QUESTION_INPUT, cwd);
  assert.equal(detail.type, 'other');
  assert.deepEqual(JSON.parse(detail.json), {
    questions: [
      {
        question: 'Which layout should the page use?',
        header: 'Layout',
        multiSelect: false,
        options: [
          { label: 'Sidebar', description: 'Navigation on the left' },
          { label: 'Top bar', description: 'Navigation across the top' },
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
  });
  assert.deepEqual(JSON.parse(toolDetail('AskUserQuestion', undefined, cwd).json), {
    questions: [],
  });
});

test('Tandem tools have no detail', () => {
  assert.equal(toolDetail('mcp__tandem__propose_plan', { goal: 'g' }, cwd), null);
});

test('detail strings are cut to 20 000 characters and flagged', () => {
  const content = 'y'.repeat(25_000);
  const detail = toolDetail('Write', { file_path: '/work/project/a.txt', content }, cwd);
  assert.equal(detail.content.length, 20_000);
  assert.equal(detail.truncated, true);
  const json = toolDetail('mcp__x__y', { text: content }, cwd);
  assert.equal(json.json.length, 20_000);
  assert.equal(json.truncated, true);
  const cutPair = toolDetail('Bash', { command: `${'x'.repeat(19_999)}🙂` }, cwd);
  assert.equal(cutPair.command, 'x'.repeat(19_999));
  assert.equal(cutPair.truncated, true);
});

test('long edit and todo lists keep the first 100 entries and are flagged', () => {
  const edits = Array.from({ length: 120 }, (_, index) => ({
    old_string: `a${index}`,
    new_string: `b${index}`,
  }));
  const detail = toolDetail('MultiEdit', { file_path: '/work/project/a.rs', edits }, cwd);
  assert.equal(detail.edits.length, 100);
  assert.deepEqual(detail.edits[99], { old: 'a99', new: 'b99' });
  assert.equal(detail.truncated, true);
});

// --- tool output ---------------------------------------------------------------------------

test('tool output joins text blocks and marks images', () => {
  assert.deepEqual(toolOutput('plain text'), { output: 'plain text', truncated: false });
  assert.deepEqual(
    toolOutput([
      { type: 'text', text: 'first' },
      { type: 'image', source: { type: 'base64', data: 'AAAA' } },
      { type: 'text', text: 'second' },
    ]),
    { output: 'first\n[image]\nsecond', truncated: false },
  );
  assert.deepEqual(toolOutput(undefined), { output: '', truncated: false });
  assert.deepEqual(toolOutput([{ type: 'document' }]), { output: '[document]', truncated: false });
});

test('long tool output keeps its start and end around a line count', () => {
  const lines = Array.from({ length: 3000 }, (_, index) => `line ${String(index).padStart(4, '0')}`);
  const text = lines.join('\n');
  const { output, truncated } = toolOutput(text);
  assert.equal(truncated, true);
  assert.ok(output.length < 12_100, `${output.length}`);
  assert.ok(output.startsWith('line 0000\nline 0001\n'));
  assert.ok(output.endsWith('line 2998\nline 2999'));
  const marker = /\n… (\d+) lines omitted …\n/.exec(output);
  assert.ok(marker, output.slice(7900, 8100));
  const [head, tail] = output.split(marker[0]);
  const kept = head.split('\n').length + tail.split('\n').length;
  assert.equal(kept + Number(marker[1]), 3000);
  assert.ok(head.length <= 8000);
  assert.ok(tail.length <= 4000);
});

test('long output without line breaks is cut by characters', () => {
  const text = 'z'.repeat(20_000);
  const { output, truncated } = toolOutput(text);
  assert.equal(truncated, true);
  assert.equal(output, `${'z'.repeat(8000)}\n… 8000 characters omitted …\n${'z'.repeat(4000)}`);
});

test('output of exactly 16 000 characters is kept whole', () => {
  const text = 'q'.repeat(16_000);
  assert.deepEqual(toolOutput(text), { output: text, truncated: false });
});
