// How full the context is and what fills it, when the prompt cache goes cold and how much
// of the plan's limits is used, worked out from what the SDK reports. No I/O: the session
// feeds it.

/**
 * The TTL Claude Code's automatic prompt cache writes on a Claude subscription within its
 * limits (the SDK's `promptCacheTtl` setting, when unset: "1 hour on a Claude
 * subscription"). Claude Code falls back to its configured TTL, which Tandem cannot read.
 */
const SUBSCRIPTION_TTL = '1h';

function count(value) {
  return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : 0;
}

/**
 * Prompt tokens the next request re-sends: input + cache read + cache creation + output of
 * a response, Claude Code's definition of `context_tokens`.
 */
export function contextTokens(usage) {
  return (
    count(usage?.input_tokens) +
    count(usage?.cache_read_input_tokens) +
    count(usage?.cache_creation_input_tokens) +
    count(usage?.output_tokens)
  );
}

/** `used` as a percentage of `max` with one decimal, or `null` without a window. */
export function percentOf(used, max) {
  if (typeof max !== 'number' || !(max > 0)) {
    return null;
  }
  return Math.round((used * 1000) / max) / 10;
}

/**
 * The context window of `model` from a result's `modelUsage`, or the largest one listed
 * when that model is missing; `null` when none is known.
 */
export function contextWindowOf(modelUsage, model) {
  if (modelUsage === null || typeof modelUsage !== 'object') {
    return null;
  }
  const own = count(modelUsage[model]?.contextWindow);
  if (own > 0) {
    return own;
  }
  const largest = Math.max(0, ...Object.values(modelUsage).map((entry) => count(entry?.contextWindow)));
  return largest > 0 ? largest : null;
}

/** The kinds of context category Claude Code names. */
const CATEGORY_KINDS = new Set(['used', 'free', 'buffer', 'deferred']);

/**
 * What a category of Claude Code's context answer is: its `kind`, or, from a Claude Code
 * that sends none (or a kind this helper does not know), the kind Claude Code itself
 * derives: `free_space` is free, the compact buffers are buffer, a deferred row is
 * deferred, anything else is used. Never read from the English name.
 */
function categoryKind(row) {
  if (CATEGORY_KINDS.has(row.kind)) {
    return row.kind;
  }
  if (row.id === 'free_space') {
    return 'free';
  }
  if (row.id === 'autocompact_buffer' || row.id === 'compact_buffer') {
    return 'buffer';
  }
  return row.isDeferred === true ? 'deferred' : 'used';
}

/**
 * The categories of Claude Code's context answer as the `usage_context` event carries
 * them: `{ id, name, tokens, kind }` in Claude Code's order, for the rows inside the
 * window (kind `used`, `free` or `buffer`). Deferred rows are tool schemas outside the
 * window and are left out. A row without a text name or a finite token count is dropped,
 * tokens are whole and never negative, and an id that is not text is `null`. `null`
 * when no row is left.
 */
export function contextCategories(answer) {
  const rows = Array.isArray(answer?.categories) ? answer.categories : [];
  const categories = rows.flatMap((row) => {
    if (row === null || typeof row !== 'object' || typeof row.name !== 'string') {
      return [];
    }
    if (typeof row.tokens !== 'number' || !Number.isFinite(row.tokens)) {
      return [];
    }
    const kind = categoryKind(row);
    if (kind === 'deferred') {
      return [];
    }
    return [
      {
        id: typeof row.id === 'string' ? row.id : null,
        name: row.name,
        tokens: Math.max(0, Math.round(row.tokens)),
        kind,
      },
    ];
  });
  return categories.length > 0 ? categories : null;
}

/**
 * The token count at which Claude Code compacts on its own, from its context answer;
 * `null` while auto-compact is off or the answer names no threshold.
 */
export function autoCompactAt(answer) {
  const at = answer?.autoCompactThreshold;
  return answer?.isAutoCompactEnabled === true &&
    typeof at === 'number' &&
    Number.isFinite(at) &&
    at > 0
    ? Math.round(at)
    : null;
}

/**
 * The TTL a response's cache writes have, read from its usage breakdown the way Claude
 * Code does: any 5-minute write means 5 minutes, else any 1-hour write means 1 hour.
 */
export function writtenTtl(usage) {
  if (count(usage?.cache_creation?.ephemeral_5m_input_tokens) > 0) {
    return '5m';
  }
  return count(usage?.cache_creation?.ephemeral_1h_input_tokens) > 0 ? '1h' : undefined;
}

/**
 * Follows the main conversation's prompt cache with Claude Code's own ledger rules: each
 * response is an entry stamped with its request time; its TTL is the one it wrote, or the
 * previous entry's when it wrote nothing or its write has no TTL breakdown (the default
 * before any entry); the cached prefix stays warm for that TTL after the last entry, if
 * that entry reported cache tokens.
 */
export function createCacheLedger({ defaultTtl = SUBSCRIPTION_TTL } = {}) {
  let last = null;
  let observed = false;
  return {
    /**
     * Records a response requested at `at` (epoch ms). Returns the `cache` event body:
     * `{ at_ms, ttl }` while the response reported cache tokens, `ttl: null` when it did
     * not, and `null` while no response has reported any.
     */
    record(at, usage) {
      const created = count(usage?.cache_creation_input_tokens);
      const cached = count(usage?.cache_read_input_tokens) + created > 0;
      const written = created > 0 ? writtenTtl(usage) : undefined;
      const ttl = written ?? last?.ttl ?? defaultTtl;
      last = { at, ttl };
      observed ||= cached;
      if (!observed) {
        return null;
      }
      return { at_ms: at, ttl: cached ? ttl : null };
    },
  };
}

/**
 * A plan window's used share as 0–100. Claude Code's rate limit events carry the API's
 * `utilization` header, a fraction (0–1); the usage endpoint answers in percent. A value
 * at or below 1 is therefore read as a fraction, so a real 1 % reads as 100 %, which only
 * a later percentage corrects; above 1 it is a percentage already.
 */
export function utilizationPercent(value) {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    return null;
  }
  const percent = value <= 1 ? value * 100 : value;
  return Math.max(0, Math.round(percent * 10) / 10);
}

/** Epoch seconds from a number of seconds or an ISO 8601 text; `null` otherwise. */
function epochSeconds(value) {
  if (typeof value === 'number' && Number.isFinite(value)) {
    return Math.floor(value);
  }
  if (typeof value === 'string') {
    const ms = Date.parse(value);
    return Number.isFinite(ms) ? Math.floor(ms / 1000) : null;
  }
  return null;
}

const SCOPED_RATE_LIMITS = { seven_day_opus: 'Opus', seven_day_sonnet: 'Sonnet' };

/** The window a `rate_limit_event`'s info updates, as a partial limits update. */
export function limitsFromRateLimit(info) {
  const pct = utilizationPercent(info?.utilization);
  if (pct === null) {
    return {};
  }
  const window = { pct, resets_at: epochSeconds(info.resetsAt) };
  const type = info.rateLimitType;
  if (type === 'five_hour' || type === 'seven_day') {
    return { [type]: window };
  }
  const name = SCOPED_RATE_LIMITS[type];
  return name ? { scoped: [{ name, ...window }] } : {};
}

/** One window of the usage answer, whose `utilization` is a percentage (0–100) already. */
function usageWindow(entry) {
  const pct = entry?.utilization;
  return typeof pct === 'number' && Number.isFinite(pct)
    ? { pct: Math.max(0, pct), resets_at: epochSeconds(entry.resets_at) }
    : null;
}

/** The windows of the SDK's usage answer, as a partial limits update. */
export function limitsFromUsage(response) {
  const limits = response?.rate_limits_available === true ? response.rate_limits : null;
  if (limits === null || typeof limits !== 'object') {
    return {};
  }
  const update = {};
  for (const key of ['five_hour', 'seven_day']) {
    const window = usageWindow(limits[key]);
    if (window) {
      update[key] = window;
    }
  }
  const scoped = (Array.isArray(limits.model_scoped) ? limits.model_scoped : []).flatMap((entry) => {
    const window = usageWindow(entry);
    return window && typeof entry.display_name === 'string'
      ? [{ name: entry.display_name, ...window }]
      : [];
  });
  if (scoped.length > 0) {
    update.scoped = scoped;
  }
  return update;
}

function sameWindow(a, b) {
  return a?.pct === b?.pct && a?.resets_at === b?.resets_at;
}

/**
 * The plan limits known so far; each update replaces the windows it names. A model's
 * weekly window is one window under any case of its name, since rate limit events name
 * it ("Opus") and the usage answer has the server's label; it keeps the name seen first.
 */
export function createLimits() {
  const windows = { five_hour: null, seven_day: null };
  /** Model windows by lower-case name: `{ name, pct, resets_at }`. */
  const scoped = new Map();
  return {
    /** Applies a partial update; true when anything changed. */
    merge(update) {
      let changed = false;
      for (const key of ['five_hour', 'seven_day']) {
        const window = update?.[key];
        if (window && !sameWindow(windows[key], window)) {
          windows[key] = { pct: window.pct, resets_at: window.resets_at };
          changed = true;
        }
      }
      for (const { name, pct, resets_at } of update?.scoped ?? []) {
        const key = name.toLowerCase();
        const known = scoped.get(key);
        if (!sameWindow(known, { pct, resets_at })) {
          scoped.set(key, { name: known?.name ?? name, pct, resets_at });
          changed = true;
        }
      }
      return changed;
    },
    snapshot() {
      return {
        five_hour: windows.five_hour,
        seven_day: windows.seven_day,
        scoped: [...scoped.values()].map((window) => ({ ...window })),
      };
    },
  };
}
