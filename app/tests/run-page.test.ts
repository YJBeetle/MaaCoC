import assert from "node:assert/strict";
import test from "node:test";
import type { NodeEvent, Status } from "../src/api.ts";
import { adviceLabel, recognizedCardLabel, runStage } from "../src/battle-panel.ts";

const status: Status = { phase: "running", currentNode: "", detail: "", uptimeMs: 0, battles: 0, panel: "" };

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
});
