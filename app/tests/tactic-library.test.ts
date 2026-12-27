import assert from "node:assert/strict";
import { test } from "node:test";
import { addPlan, loadPlan, matchesDraft, planName, usePreset } from "../src/pages/tactic-library.ts";

function draft() {
  const card = "Unit/6_Balloon";
  return {
    strategy: "air-probe" as const, army: { entries: [{ id: card, count: 4 }] },
    tactics: {
      enabled: true, prepareCamera: true,
      steps: [{ card, count: 1, x: 150, y: 310, delayMs: 0, intervalMs: 100 }],
    },
  };
}

test("方案名称去掉两端空格，按 Unicode 字符计数，拒绝空白、控制字符和重名", () => {
  const saved = addPlan(draft(), [], "  气球  ", false);
  assert.equal(saved[0].name, "气球");
  assert.equal(planName("气球", saved, "气球"), "气球");
  assert.equal(planName("🎈".repeat(32), saved), "🎈".repeat(32));
  for (const name of ["  ", "气球\n", "\u0000", "🎈".repeat(33), " 气球 "]) {
    assert.throws(() => planName(name, saved));
  }
});

test("另存方案只保留战术和可选卡组，编辑草稿和再次载入都不篡改快照", () => {
  const current = { ...draft(), preferredDevice: "example", autoStart: true };
  const [plan] = addPlan(current, [], "探路", true);
  assert.equal(matchesDraft(plan, current), true);
  assert.deepEqual(loadPlan(plan), draft());
  current.army.entries[0].count++;
  assert.equal(matchesDraft(plan, current), false);
  current.tactics.steps[0].count++;
  loadPlan(plan).tactics.steps[0].count++;
  assert.deepEqual(loadPlan(plan), draft());
});

test("仅保存战术时，载入不动本地配兵，切换预设时保留步骤并关闭自定义", () => {
  const current = draft();
  const [plan] = addPlan(current, [], "不换配兵", false);
  current.army.entries = [];
  assert.equal(matchesDraft(plan, current), true);
  assert.equal("army" in loadPlan(plan), false);
  assert.throws(() => addPlan(current, [], "空配兵", true), /本地卡组为空/);
  assert.deepEqual(usePreset("left-spread", current.tactics), {
    strategy: "left-spread", tactics: { ...current.tactics, enabled: false },
  });
  assert.equal(current.tactics.enabled, true);
});

test("方案满 32 份时不会覆盖旧方案", () => {
  const saved = Array.from({ length: 32 }, (_, i) => ({ ...draft(), name: String(i) }));
  assert.throws(() => addPlan(draft(), saved, "额外方案", false), /32/);
  assert.equal(saved.length, 32);
});

test("智能选边可独立保存和恢复，切换预设仅关闭自定义而保留步骤", () => {
  const current = draft();
  const smart = { ...current, ...usePreset("smart-spread", current.tactics) };
  const [saved] = addPlan(smart, [], "自动选边", true);
  assert.equal(saved.strategy, "smart-spread");
  assert.equal(saved.tactics.enabled, false);
  assert.deepEqual(saved.tactics.steps, current.tactics.steps);
  assert.deepEqual(loadPlan(saved), smart);
});

test("草稿比较忽略对象键顺序，但保留卡组顺序和未启用的步骤", () => {
  const current = draft();
  current.tactics.enabled = false;
  current.army.entries.push({ id: "Unit/1_Archer", count: 1 });
  const [plan] = addPlan(current, [], "测试", true);
  const { enabled, prepareCamera, steps } = current.tactics;
  current.tactics = { steps, prepareCamera, enabled };
  assert.equal(matchesDraft(plan, current), true);
  current.army.entries.reverse();
  assert.equal(matchesDraft(plan, current), false);
  current.army.entries.reverse();
  steps[0].intervalMs++;
  assert.equal(matchesDraft(plan, current), false);
});
