import { test } from 'node:test';
import assert from 'node:assert/strict';
import { NO_PREFERENCE, answeredInput, questionRequest } from '../src/questions.mjs';
import { QUESTION_INPUT } from './support/mock-sdk.mjs';

const LAYOUT = 'Which layout should the page use?';
const CHECKS = 'Which checks should run?';
const SIDEBAR_PREVIEW = QUESTION_INPUT.questions[0].options[0].preview;

test('questionRequest gives each question its header, multi_select and options with previews or null', () => {
  assert.deepEqual(questionRequest(QUESTION_INPUT), [
    {
      question: LAYOUT,
      header: 'Layout',
      multi_select: false,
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
      question: CHECKS,
      header: 'Checks',
      multi_select: true,
      options: [
        { label: 'Tests', description: 'cargo test', preview: null },
        { label: 'Lint', description: 'cargo clippy', preview: null },
      ],
    },
  ]);
});

test('questionRequest skips questions and options without text', () => {
  const input = {
    questions: [
      { header: 'No text', options: [{ label: 'A' }] },
      null,
      {
        question: 'Which one?',
        options: [{ description: 'no label' }, null, { label: 'B', preview: 7 }],
      },
    ],
  };
  assert.deepEqual(questionRequest(input), [
    {
      question: 'Which one?',
      header: '',
      multi_select: false,
      options: [{ label: 'B', description: '', preview: null }],
    },
  ]);
  assert.deepEqual(questionRequest({}), []);
  assert.deepEqual(questionRequest(undefined), []);
  assert.deepEqual(questionRequest({ questions: 'many' }), []);
});

test('answeredInput keeps the input and adds the answers and the chosen previews', () => {
  const answers = { [LAYOUT]: 'Sidebar', [CHECKS]: 'Tests, Lint' };
  const previews = { [LAYOUT]: SIDEBAR_PREVIEW };
  assert.deepEqual(answeredInput(QUESTION_INPUT, { answers, previews }, false), {
    ...QUESTION_INPUT,
    answers,
    annotations: { [LAYOUT]: { preview: SIDEBAR_PREVIEW } },
  });
});

test("answeredInput drops a preview that is not one of the question's options", () => {
  const answers = { [LAYOUT]: 'Sidebar', [CHECKS]: 'Tests' };
  const previews = { [LAYOUT]: '<p>Something else</p>', [CHECKS]: SIDEBAR_PREVIEW };
  const result = answeredInput(QUESTION_INPUT, { answers, previews }, true);
  assert.deepEqual(result, { ...QUESTION_INPUT, answers });
  assert.ok(!('annotations' in result));
});

test('a missing or empty answer reads [No preference]', () => {
  const result = answeredInput(QUESTION_INPUT, { answers: { [LAYOUT]: '' } }, false);
  assert.deepEqual(result.answers, { [LAYOUT]: NO_PREFERENCE, [CHECKS]: NO_PREFERENCE });
  assert.equal(NO_PREFERENCE, '[No preference]');
  const other = answeredInput(QUESTION_INPUT, { answers: { [LAYOUT]: 3, Unknown: 'x' } }, false);
  assert.deepEqual(other.answers, { [LAYOUT]: NO_PREFERENCE, [CHECKS]: NO_PREFERENCE });
});

test('a dismissal answers [No preference] and says dismissed only with the capability', () => {
  const response = { answers: {}, dismissed: true };
  const supported = answeredInput(QUESTION_INPUT, response, true);
  assert.deepEqual(supported, {
    ...QUESTION_INPUT,
    answers: { [LAYOUT]: NO_PREFERENCE, [CHECKS]: NO_PREFERENCE },
    annotations: {
      [LAYOUT]: { unanswered: 'dismissed' },
      [CHECKS]: { unanswered: 'dismissed' },
    },
  });
  const unsupported = answeredInput(QUESTION_INPUT, response, false);
  assert.deepEqual(unsupported, {
    ...QUESTION_INPUT,
    answers: { [LAYOUT]: NO_PREFERENCE, [CHECKS]: NO_PREFERENCE },
  });
  assert.ok(!('annotations' in unsupported));
});

test('a response without answers, as when Tandem closes, is a dismissal', () => {
  const closing = { ok: false, allow: false, text: 'Tandem is closing.' };
  assert.deepEqual(answeredInput(QUESTION_INPUT, closing, true), {
    ...QUESTION_INPUT,
    answers: { [LAYOUT]: NO_PREFERENCE, [CHECKS]: NO_PREFERENCE },
    annotations: {
      [LAYOUT]: { unanswered: 'dismissed' },
      [CHECKS]: { unanswered: 'dismissed' },
    },
  });
  assert.deepEqual(answeredInput(QUESTION_INPUT, { answers: null }, false).answers, {
    [LAYOUT]: NO_PREFERENCE,
    [CHECKS]: NO_PREFERENCE,
  });
});
