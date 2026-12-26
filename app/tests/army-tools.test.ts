import { test } from "node:test";
import assert from "node:assert/strict";
import { changedCards, matchesCard, tacticPoint } from "../src/pages/army-tools.ts";

test("战术坐标按整个画面换算并拒绝上下遮罩", () => {
  assert.deepEqual(tacticPoint(0.5, 0.5), { x: 640, y: 360 });
  assert.deepEqual(tacticPoint(0, 40/720), { x: 0, y: 40 });
  assert.deepEqual(tacticPoint(0.99999, 560/720), { x: 1279, y: 560 });
  assert.equal(tacticPoint(0.5, 39/720), null);
  assert.equal(tacticPoint(0.5, 561/720), null);
  assert.equal(tacticPoint(1, 0.5), null);
});

test("卡组差异包含新增、删除和改量，省略相同卡牌", () => {
  const phone = { entries: [{ id: "a", count: 1 }, { id: "b", count: 9 }, { id: "c", count: 1 }] };
  const local = { entries: [{ id: "b", count: 1 }, { id: "a", count: 1 }, { id: "d", count: 1 }] };
  assert.deepEqual([...changedCards(local, phone)], [["b", 9], ["c", 1], ["d", 0]]);
});

test("卡牌可用中文、忽略标点的英文或编号检索", () => {
  const card = { id: "Unit/10_P.E.K.K.A", name: "P.E.K.K.A", group: "Unit", preview: "" };
  for (const query of ["皮卡", "pekka", "P.E.K.", "10"]) assert.ok(matchesCard(card, query));
});
