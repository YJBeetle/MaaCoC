import assert from "node:assert/strict";
import test from "node:test";
import { sessionTrend } from "../src/pages/session-trend.ts";

function session(startedAtMs: number, net: number) {
  const resource = { net, observedMs: 60000, perHour: null, etaMs: null };
  return { startedAtMs, active: false, resources: [resource, { ...resource, observedMs: 59999 }, { ...resource, net: null }] };
}

test("trend preserves missing readings and separates losses from zeros", () => {
  const history = [session(3, 0), session(1, -2), session(2, 4), { ...session(4, 80), active: true }];
  const trend = sessionTrend(history);
  assert.deepEqual(trend.map(p => p.rates[0]), [-120, 240, 0]);
  assert.deepEqual(trend[0].rates, [-120, null, null]);
  assert.deepEqual(trend[0].widths, [50, 0, 0]);
  assert.equal(history[0].startedAtMs, 3);
});

test("trend shows only the most recent twelve completed sessions", () => {
  const trend = sessionTrend(Array.from({ length: 16 }, (_, i) => session(i + 1, i)));
  assert.equal(trend.length, 12);
  assert.equal(trend[0].run.startedAtMs, 5);
});
