import assert from "node:assert/strict";
import test from "node:test";
import { DEFAULT_SETTINGS } from "../src/api.ts";
import { comparePlans } from "../src/pages/army-sharing.ts";

const archer = "Unit/1_Archer", balloon = "Unit/6_Balloon", spell = "Spell/SpellSpeed";
const local = {
  ...DEFAULT_SETTINGS,
  army: { entries: [{ id: archer, count: 2 }, { id: balloon, count: 4 }] },
};
const step = { card: spell, count: 3, intervalMs: 100, delayMs: 1000, x: 200, y: 200 };
const incoming = {
  strategy: "air-probe" as const,
  tactics: { enabled: true, prepareCamera: true, steps: [step, { ...step, count: 1 }, { ...step, card: balloon }] },
};

test("预览遵循对方卡组顺序，追加即将移除的本地卡牌", () => {
  const army = { entries: [{ id: spell, count: 4 }, { id: balloon, count: 6 }] };
  const diff = comparePlans(local, { ...incoming, army });
  assert.deepEqual(diff.cards, [
    { id: spell, before: 0, after: 4 },
    { id: balloon, before: 4, after: 6 },
    { id: archer, before: 2, after: 0 },
  ]);
  assert.deepEqual(diff.missing, []);
  assert.equal(diff.duration, 3700);
  assert.equal(local.army.entries[0].count, 2);
});

test("纯战术预览保留本地卡组，并按保留的卡牌检查缺失项目", () => {
  const diff = comparePlans(local, incoming);
  assert.deepEqual(diff.cards, []);
  assert.deepEqual(diff.missing, [spell]);
  assert.deepEqual(comparePlans(DEFAULT_SETTINGS, incoming).missing, [spell, balloon]);
});
