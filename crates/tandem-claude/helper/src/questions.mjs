// Claude's AskUserQuestion: the questions as Tandem's dialog gets them, and the tool input
// that carries the user's answers back to Claude Code.

export const QUESTION_TOOL = 'AskUserQuestion';
/**
 * Claude Code lists this in its init message's capabilities when an answer may say how a
 * question went unanswered.
 */
export const UNANSWERED_CAPABILITY = 'ask_user_question_unanswered_v1';
/** The answer Claude reads as "no answer". */
export const NO_PREFERENCE = '[No preference]';

function text(value) {
  return typeof value === 'string' ? value : '';
}

function questionsOf(input) {
  const questions = Array.isArray(input?.questions) ? input.questions : [];
  return questions.filter((question) => typeof question?.question === 'string');
}

/**
 * The `questions` of a `question` request: each question's text, header, whether several
 * options may be chosen, and its options with their previews (`null` for none).
 */
export function questionRequest(input) {
  return questionsOf(input).map((question) => ({
    question: question.question,
    header: text(question.header),
    multi_select: question.multiSelect === true,
    options: (Array.isArray(question.options) ? question.options : [])
      .filter((option) => typeof option?.label === 'string')
      .map((option) => ({
        label: option.label,
        description: text(option.description),
        preview: typeof option.preview === 'string' ? option.preview : null,
      })),
  }));
}

/**
 * Claude Code's `input` with the user's answers, for `updatedInput`. `response` is Tandem's
 * `response` frame: `answers` and `previews` by question text, or `dismissed: true`. A
 * response without answers, such as the one when Tandem closes, counts as a dismissal. A
 * dismissed or missing answer reads `[No preference]`, and with `unansweredSupported` a
 * dismissal also marks each question `unanswered: 'dismissed'`. A preview goes back only
 * when it is one of the question's own option previews, as Claude Code requires.
 */
export function answeredInput(input, response, unansweredSupported) {
  const given =
    response?.answers !== null && typeof response?.answers === 'object' ? response.answers : null;
  const dismissed = response?.dismissed === true || given === null;
  const answers = {};
  const annotations = {};
  for (const { question, options } of questionsOf(input)) {
    const answer = dismissed ? '' : text(given[question]);
    answers[question] = answer === '' ? NO_PREFERENCE : answer;
    if (dismissed) {
      if (unansweredSupported) {
        annotations[question] = { unanswered: 'dismissed' };
      }
      continue;
    }
    const preview = response?.previews?.[question];
    const known = Array.isArray(options) && options.some((option) => option?.preview === preview);
    if (typeof preview === 'string' && known) {
      annotations[question] = { preview };
    }
  }
  return Object.keys(annotations).length === 0
    ? { ...input, answers }
    : { ...input, answers, annotations };
}
