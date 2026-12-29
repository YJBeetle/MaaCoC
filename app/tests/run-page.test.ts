import assert from "node:assert/strict";
import test from "node:test";
import { DEFAULT_SETTINGS, type NodeEvent, type Status } from "../src/api.ts";
import { adviceLabel, placementSummary, recognizedCardLabel, runStage, strategyLabel } from "../src/battle-panel.ts";

const status: Status = { phase: "running", currentNode: "", detail: "", uptimeMs: 0, battles: 0, panel: "", clanGamesStatus: null };

test("recovery actions supersede earlier stages, recognition misses do not", () => {
  const events = [
    { kind: "action", node: "StorageContinue", hit: true },
    { kind: "action", node: "OpenBoxSkipConfirm", hit: true },
    { kind: "recognition", node: "FindNext", hit: false },
  ] as NodeEvent[];
  assert.equal(runStage(status, events), "确认领取宝箱");
  events.push({ kind: "action", node: "ConnectionLostRetry", hit: true } as NodeEvent);
  assert.equal(runStage(status, events), "重试游戏连接");
  assert.equal(runStage({ ...status, taskKind: "readArmy" }, events), "读取手机卡组");
});

test("the current stage is available before the next event batch", () => {
  assert.equal(runStage({ ...status, currentNode: "DeploySpell3!" }, []), "投放法术");
  assert.equal(runStage({ ...status, currentNode: "LootRetry" }, []), "重读战利品");
  assert.equal(runStage({ ...status, currentNode: "Tactic5Tap0" }, []), "执行自定义战术");
});

test("card labels use recognized names and keep zero distinct from an unknown count", () => {
  const card = { id: "Unit/1_Archer", name: "Archer", score: 0.981, x: 300, icon: "" };
  assert.deepEqual(recognizedCardLabel(card), { name: "弓箭手", count: "", title: "弓箭手 · 匹配分数 0.981" });
  assert.equal(recognizedCardLabel({ ...card, count: null }).count, "");
  assert.equal(recognizedCardLabel({ ...card, count: 0 }).count, "×0");
  assert.equal(recognizedCardLabel({ ...card, count: 40 }).count, "×40");
  assert.equal(recognizedCardLabel({ ...card, name: "活动卡" }).name, "活动卡");
});

test("card suggestions are distinct from the active strategy", () => {
  assert.equal(adviceLabel(null), "");
  assert.equal(adviceLabel({ strategy: "air-probe", reason: "气球充足" }), "建议 · 气球探路");
  assert.equal(adviceLabel({ strategy: "smart-spread", reason: "" }), "建议 · 智能选边（试验）");
});

test("智能选边显示准备、回退与每个投放节点", () => {
  const stage = (node: string) => runStage({ ...status, currentNode: node + "!" }, []);
  assert.equal(stage("SmartInspect"), "等待镜头稳定");
  assert.equal(stage("SmartConfirm"), "确认进攻方向");
  assert.equal(stage("SmartFallback"), "回退到左侧分散");
  assert.equal(stage("SmartReset"), "重置选边状态");
  for (let i = 1; i <= 3; i++) assert.equal(stage("SmartUnit" + i), "分散投放兵种");
  for (let i = 1; i <= 5; i++) assert.equal(stage("SmartSpell" + i), "分散投放法术");
  assert.equal(stage("SmartHero"), "投放英雄");
  assert.equal(stage("SmartSiege"), "投放战车");
  assert.equal(stage("SpreadUnit2"), "分散投放兵种");
  assert.equal(stage("SpreadSpell5"), "分散投放法术");
});

test("本场选边不依赖收益筛选，也不会把之前的方向建议当成实际投放", () => {
  const smart = { ...DEFAULT_SETTINGS, strategy: "smart-spread" as const };
  const placement: NonNullable<Status["placement"]> = {
    side: "right", reason: "右侧仓库集中", points: [[1060, 230], [1130, 310]], warehouses: 4,
  };
  const advice: Status["latestLoot"] = {
    decision: "attack", skips: 0, maxSkips: 30, amounts: null, advice: { side: "left", reason: "建议从左侧进攻" },
  };
  const actual = { ...status, placement };
  const result = placementSummary(actual, smart);
  assert.equal(DEFAULT_SETTINGS.strategy, "spells-first");
  assert.equal(smart.lootFilter.enabled, false);
  assert.equal(strategyLabel(smart), "智能选边（试验）");
  assert.deepEqual(result, { heading: "本场选边 · 右侧进攻", reason: "右侧仓库集中", counts: "识别到 4 座仓库 · 2 个落点", coordinates: "(1060, 230)、(1130, 310)" });
  assert.deepEqual(placementSummary({ ...actual, latestLoot: advice }, smart), result);
  assert.equal(placementSummary({ ...status, latestLoot: advice }, smart), null);
  assert.equal(placementSummary({ ...actual, placement: null }, smart), null);
  assert.equal(placementSummary({ ...actual, phase: "ready" }, smart), null);
  assert.equal(placementSummary({ ...actual, taskKind: "readArmy" }, smart), null);
  assert.equal(placementSummary(actual, DEFAULT_SETTINGS), null);
  const custom = { ...smart, tactics: { ...smart.tactics, enabled: true } };
  assert.equal(placementSummary(actual, custom), null);
  assert.match(strategyLabel(custom), /自定义战术.*智能选边（试验）未启用/);
  placement.side = "left";
  assert.equal(placementSummary(actual, smart)?.heading, "本场选边 · 左侧进攻");
  placement.side = null;
  placement.reason = "未确认可下兵边界";
  assert.deepEqual(placementSummary(actual, smart), {
    heading: "本场回退 · 左侧分散投放", reason: placement.reason, counts: "识别到 4 座仓库", coordinates: "",
  });
});
