import { test } from 'node:test';
import assert from 'node:assert/strict';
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
  utilizationPercent,
  writtenTtl,
} from '../src/usage.mjs';
import { CONTEXT_USAGE } from './support/mock-sdk.mjs';

// --- context -------------------------------------------------------------------------------

test('context tokens add input, both cache counts and output', () => {
  assert.equal(
    contextTokens({
      input_tokens: 10,
      cache_read_input_tokens: 80_000,
      cache_creation_input_tokens: 4000,
      output_tokens: 200,
    }),
    84_210,
  );
  assert.equal(contextTokens({ input_tokens: 5 }), 5);
  assert.equal(contextTokens(undefined), 0);
});

test('percentOf keeps one decimal and needs a known window', () => {
  assert.equal(percentOf(84_210, 200_000), 42.1);
  assert.equal(percentOf(1, 3), 33.3);
  assert.equal(percentOf(10, 0), null);
  assert.equal(percentOf(10, null), null);
});

test('the context window comes from the model of the main conversation', () => {
  const modelUsage = {
    'claude-haiku-4-5': { contextWindow: 200_000 },
    'claude-opus-5-5': { contextWindow: 1_000_000 },
  };
  assert.equal(contextWindowOf(modelUsage, 'claude-opus-5-5'), 1_000_000);
  assert.equal(contextWindowOf(modelUsage, 'unknown'), 1_000_000, 'the largest otherwise');
  assert.equal(contextWindowOf(undefined, 'x'), null);
  assert.equal(contextWindowOf({ a: { contextWindow: 0 } }, 'a'), null);
});

// --- context categories --------------------------------------------------------------------

test('the categories are the rows inside the window in Claude Code\'s order', () => {
  assert.deepEqual(contextCategories(CONTEXT_USAGE), [
    { id: 'system_prompt', name: 'System prompt', tokens: 3_100, kind: 'used' },
    { id: 'system_tools', name: 'System tools', tokens: 14_200, kind: 'used' },
    { id: 'mcp_tools', name: 'MCP tools', tokens: 1_300, kind: 'used' },
    { id: 'memory_files', name: 'Memory files', tokens: 2_400, kind: 'used' },
    { id: 'skills', name: 'Skills', tokens: 900, kind: 'used' },
    { id: 'messages', name: 'Messages', tokens: 62_310, kind: 'used' },
    { id: 'autocompact_buffer', name: 'Autocompact buffer', tokens: 33_000, kind: 'buffer' },
    { id: 'free_space', name: 'Free space', tokens: 82_790, kind: 'free' },
  ]);
});

test('a row without a known kind is classified by its id', () => {
  const rows = [
    { id: 'free_space', name: 'Free space', tokens: 10 },
    { id: 'autocompact_buffer', name: 'Autocompact buffer', tokens: 20 },
    { id: 'compact_buffer', name: 'Compact buffer', tokens: 30 },
    { id: 'mcp_tools_deferred', name: 'MCP tools (deferred)', tokens: 40, isDeferred: true },
    { id: 'skills', name: 'Skills', tokens: 50 },
  ];
  const expected = [
    { id: 'free_space', name: 'Free space', tokens: 10, kind: 'free' },
    { id: 'autocompact_buffer', name: 'Autocompact buffer', tokens: 20, kind: 'buffer' },
    { id: 'compact_buffer', name: 'Compact buffer', tokens: 30, kind: 'buffer' },
    { id: 'skills', name: 'Skills', tokens: 50, kind: 'used' },
  ];
  assert.deepEqual(contextCategories({ categories: rows }), expected, 'no kind');
  assert.deepEqual(
    contextCategories({ categories: rows.map((row) => ({ ...row, kind: 'reserved' })) }),
    expected,
    'an unknown kind',
  );
});

test('rows without a text name or a finite token count are dropped', () => {
  assert.deepEqual(
    contextCategories({
      categories: [
        null,
        { id: 'a', name: 42, tokens: 1, kind: 'used' },
        { id: 'b', tokens: 1, kind: 'used' },
        { id: 'c', name: 'C', tokens: 'many', kind: 'used' },
        { id: 'd', name: 'D', tokens: NaN, kind: 'used' },
        { id: 'e', name: 'E', tokens: Infinity, kind: 'used' },
        { id: 'f', name: 'F', tokens: 12.6, kind: 'used' },
        { id: 'g', name: 'G', tokens: -4, kind: 'free' },
        { id: 7, name: 'H', tokens: 5, kind: 'used' },
      ],
    }),
    [
      { id: 'f', name: 'F', tokens: 13, kind: 'used' },
      { id: 'g', name: 'G', tokens: 0, kind: 'free' },
      { id: null, name: 'H', tokens: 5, kind: 'used' },
    ],
  );
});

test('an answer without rows inside the window has no categories', () => {
  assert.equal(contextCategories(undefined), null);
  assert.equal(contextCategories({ totalTokens: 10, maxTokens: 100 }), null);
  assert.equal(contextCategories({ categories: [] }), null);
  assert.equal(
    contextCategories({
      categories: [
        { id: 'mcp_tools_deferred', name: 'MCP tools (deferred)', tokens: 5_000, kind: 'deferred' },
        { id: 'system_tools_deferred', name: 'System tools (deferred)', tokens: 9, isDeferred: true },
      ],
    }),
    null,
  );
});

test('the auto-compact point is known only while auto-compact is on', () => {
  assert.equal(autoCompactAt({ isAutoCompactEnabled: true, autoCompactThreshold: 167_000 }), 167_000);
  assert.equal(autoCompactAt({ isAutoCompactEnabled: true, autoCompactThreshold: 167_000.4 }), 167_000);
  assert.equal(autoCompactAt({ isAutoCompactEnabled: false, autoCompactThreshold: 167_000 }), null);
  assert.equal(autoCompactAt({ isAutoCompactEnabled: true }), null);
  assert.equal(autoCompactAt({ isAutoCompactEnabled: true, autoCompactThreshold: NaN }), null);
  assert.equal(autoCompactAt({ isAutoCompactEnabled: true, autoCompactThreshold: 0 }), null);
  assert.equal(autoCompactAt(undefined), null);
});

// --- prompt cache --------------------------------------------------------------------------

function usage(read, creation, { m5 = 0, h1 = 0 } = {}) {
  return {
    input_tokens: 3,
    output_tokens: 50,
    cache_read_input_tokens: read,
    cache_creation_input_tokens: creation,
    cache_creation: { ephemeral_5m_input_tokens: m5, ephemeral_1h_input_tokens: h1 },
  };
}

test('the written TTL checks 5-minute writes first, like Claude Code', () => {
  assert.equal(writtenTtl(usage(0, 10, { h1: 10 })), '1h');
  assert.equal(writtenTtl(usage(0, 10, { m5: 10 })), '5m');
  assert.equal(writtenTtl(usage(0, 20, { m5: 10, h1: 10 })), '5m');
  assert.equal(writtenTtl(usage(10, 0)), undefined);
  assert.equal(writtenTtl({}), undefined);
});

test('a response that wrote the cache starts its TTL at the request time', () => {
  const ledger = createCacheLedger();
  assert.deepEqual(ledger.record(1000, usage(0, 500, { h1: 500 })), { at_ms: 1000, ttl: '1h' });
  assert.deepEqual(ledger.record(2000, usage(500, 20, { m5: 20 })), { at_ms: 2000, ttl: '5m' });
});

test('a response that only read the cache keeps the TTL written before it', () => {
  const ledger = createCacheLedger();
  ledger.record(1000, usage(0, 500, { m5: 500 }));
  assert.deepEqual(ledger.record(5000, usage(500, 0)), { at_ms: 5000, ttl: '5m' });
});

test('without a breakdown or an earlier write the TTL is the subscription default', () => {
  assert.deepEqual(createCacheLedger().record(1000, usage(500, 0)), { at_ms: 1000, ttl: '1h' });
  const plain = { input_tokens: 1, cache_read_input_tokens: 0, cache_creation_input_tokens: 9 };
  assert.deepEqual(createCacheLedger().record(1000, plain), { at_ms: 1000, ttl: '1h' });
  assert.deepEqual(createCacheLedger({ defaultTtl: '5m' }).record(1000, plain), {
    at_ms: 1000,
    ttl: '5m',
  });
});

test('a cache write without a breakdown keeps the TTL written before it', () => {
  const ledger = createCacheLedger();
  ledger.record(1000, usage(0, 500, { m5: 500 }));
  const plain = { input_tokens: 1, cache_read_input_tokens: 500, cache_creation_input_tokens: 9 };
  assert.deepEqual(ledger.record(2000, plain), { at_ms: 2000, ttl: '5m' });
});

test('a response without cache tokens is cold once caching was seen, else unknown', () => {
  const ledger = createCacheLedger();
  assert.equal(ledger.record(1000, usage(0, 0)), null, 'caching not seen yet');
  ledger.record(2000, usage(0, 100, { h1: 100 }));
  assert.deepEqual(ledger.record(3000, usage(0, 0)), { at_ms: 3000, ttl: null });
  assert.deepEqual(
    ledger.record(4000, usage(100, 0)),
    { at_ms: 4000, ttl: '1h' },
    'the TTL of the last entry carries over a cold one',
  );
});

// --- plan limits ---------------------------------------------------------------------------

test('utilization at or below 1 is a fraction, above 1 a percentage', () => {
  // Claude Code's rate limit headers report a fraction; the usage endpoint a percentage.
  // A value of exactly 1 or less is read as a fraction, so 1 means 100 %.
  assert.equal(utilizationPercent(0.42), 42);
  assert.equal(utilizationPercent(1), 100);
  assert.equal(utilizationPercent(0), 0);
  assert.equal(utilizationPercent(37), 37);
  assert.equal(utilizationPercent(120), 120);
  assert.equal(utilizationPercent(-0.5), 0);
  assert.equal(utilizationPercent(null), null);
  assert.equal(utilizationPercent(Number.NaN), null);
});

test('a rate limit event updates its own window', () => {
  assert.deepEqual(
    limitsFromRateLimit({
      status: 'allowed_warning',
      rateLimitType: 'five_hour',
      utilization: 0.81,
      resetsAt: 1_763_480_000,
    }),
    { five_hour: { pct: 81, resets_at: 1_763_480_000 } },
  );
  assert.deepEqual(
    limitsFromRateLimit({ status: 'allowed', rateLimitType: 'seven_day', utilization: 55 }),
    { seven_day: { pct: 55, resets_at: null } },
  );
  assert.deepEqual(
    limitsFromRateLimit({ status: 'allowed', rateLimitType: 'seven_day_opus', utilization: 0.1 }),
    { scoped: [{ name: 'Opus', pct: 10, resets_at: null }] },
  );
  assert.deepEqual(
    limitsFromRateLimit({
      status: 'allowed',
      rateLimitType: 'seven_day_sonnet',
      utilization: 0.2,
      resetsAt: 9.7,
    }),
    { scoped: [{ name: 'Sonnet', pct: 20, resets_at: 9 }] },
  );
  for (const info of [
    { status: 'rejected', rateLimitType: 'overage', utilization: 0.5 },
    { status: 'allowed', rateLimitType: 'five_hour' },
    { status: 'allowed' },
    undefined,
  ]) {
    assert.deepEqual(limitsFromRateLimit(info), {}, JSON.stringify(info));
  }
});

test('the usage answer gives the 5-hour, weekly and per-model windows', () => {
  assert.deepEqual(
    limitsFromUsage({
      rate_limits_available: true,
      rate_limits: {
        five_hour: { utilization: 37, resets_at: '2026-11-18T15:40:00.000Z' },
        seven_day: { utilization: 12.5, resets_at: '2026-11-23T09:00:00+00:00' },
        seven_day_opus: { utilization: 0, resets_at: null },
        model_scoped: [
          { display_name: 'Fable', utilization: 64, resets_at: '2026-11-23T09:00:00Z' },
          { display_name: 'Empty', utilization: null, resets_at: null },
        ],
      },
    }),
    {
      five_hour: { pct: 37, resets_at: Date.parse('2026-11-18T15:40:00Z') / 1000 },
      seven_day: { pct: 12.5, resets_at: Date.parse('2026-11-23T09:00:00Z') / 1000 },
      scoped: [{ name: 'Fable', pct: 64, resets_at: Date.parse('2026-11-23T09:00:00Z') / 1000 }],
    },
  );
  assert.deepEqual(
    limitsFromUsage({
      rate_limits_available: true,
      rate_limits: { five_hour: { utilization: null, resets_at: null }, seven_day: null },
    }),
    {},
  );
  assert.deepEqual(limitsFromUsage({ rate_limits_available: false, rate_limits: null }), {});
  assert.deepEqual(limitsFromUsage(undefined), {});
});

test('limits merge per window and the newest value wins', () => {
  const limits = createLimits();
  assert.equal(limits.merge({}), false, 'nothing changed');
  assert.equal(
    limits.merge({
      five_hour: { pct: 10, resets_at: 100 },
      scoped: [{ name: 'Fable', pct: 5, resets_at: 300 }],
    }),
    true,
  );
  assert.equal(limits.merge({ seven_day: { pct: 20, resets_at: 200 } }), true);
  assert.equal(limits.merge({ seven_day: { pct: 20, resets_at: 200 } }), false, 'same value');
  assert.equal(
    limits.merge({
      five_hour: { pct: 11, resets_at: 100 },
      scoped: [{ name: 'Opus', pct: 1, resets_at: null }],
    }),
    true,
  );
  assert.deepEqual(limits.snapshot(), {
    five_hour: { pct: 11, resets_at: 100 },
    seven_day: { pct: 20, resets_at: 200 },
    scoped: [
      { name: 'Fable', pct: 5, resets_at: 300 },
      { name: 'Opus', pct: 1, resets_at: null },
    ],
  });
  assert.deepEqual(createLimits().snapshot(), { five_hour: null, seven_day: null, scoped: [] });
});

test('a model limit is one window whatever the case of its name', () => {
  const limits = createLimits();
  limits.merge(limitsFromRateLimit({ rateLimitType: 'seven_day_opus', utilization: 0.1 }));
  assert.equal(
    limits.merge(
      limitsFromUsage({
        rate_limits_available: true,
        rate_limits: { model_scoped: [{ display_name: 'opus', utilization: 12, resets_at: null }] },
      }),
    ),
    true,
  );
  assert.deepEqual(limits.snapshot().scoped, [{ name: 'Opus', pct: 12, resets_at: null }]);
  assert.equal(limits.merge({ scoped: [{ name: 'OPUS', pct: 12, resets_at: null }] }), false);
});
