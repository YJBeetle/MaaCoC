import assert from "node:assert/strict";
import test from "node:test";
import type { ClanChallenge, ClanGamesReport } from "../src/api.ts";
import { ClanReader, clanProgress, clanTasks, clanTime } from "../src/clan-games.ts";

const task: ClanChallenge = {
  slot: 1, title: "摧毁箭塔", description: null, points: 200, active: false, progress: null,
  recommended: false, reason: "", icon: null,
};
const report: ClanGamesReport = {
  readAt: 10_000, remainingMinutes: 681, personal: 6200, personalGoal: 10000, clan: 42600, clanGoal: 50000,
  tasks: [task, { ...task, slot: 2, recommended: true, reason: "可随刷资源完成" }, { ...task, slot: 3 }],
  note: "",
};

test("竞赛倒计时使用读取时间推算，未读到时间和已过期分别提示", () => {
  assert.deepEqual(clanTime(report, 0), { label: "11 小时 21 分钟", expired: false });
  assert.deepEqual(clanTime(report, report.readAt + 21 * 60_000), { label: "11 小时", expired: false });
  assert.deepEqual(clanTime(report, report.readAt + 681 * 60_000 - 1), { label: "1 分钟", expired: false });
  assert.deepEqual(clanTime(report, report.readAt + 681 * 60_000), { label: "预计已结束", expired: true });
  assert.deepEqual(clanTime({ ...report, remainingMinutes: null }, report.readAt), { label: "未识别", expired: false });
});

test("积分缺失时不显示虚假进度，超过目标时进度条止于 100%", () => {
  assert.deepEqual(clanProgress(6200, 10000), { percent: 62, missing: 3800 });
  assert.deepEqual(clanProgress(0, 10000), { percent: 0, missing: 10000 });
  assert.deepEqual(clanProgress(50001, 50000), { percent: 100, missing: 0 });
  assert.equal(clanProgress(null, 50000), null);
  assert.equal(clanProgress(2000, null), null);
  assert.equal(clanProgress(2000, 0), null);
});

test("正在挑战优先于推荐，其他挑战保留屏幕顺序，过期后撤下推荐", () => {
  const sorted = clanTasks(report, false);
  assert.equal(sorted.pinned?.reason, "可随刷资源完成");
  assert.deepEqual(sorted.others.map(t => t.slot), [1, 3]);
  const current = { ...task, active: true, slot: 4, progress: "0/15", points: null };
  const active = clanTasks({ ...report, tasks: [...report.tasks, current] }, false);
  assert.equal(active.pinned, current);
  assert.deepEqual(active.others, report.tasks);
  assert.deepEqual(clanTasks(report, true), { pinned: undefined, others: report.tasks });
  assert.deepEqual(clanTasks({ ...report, tasks: [] }, false), { pinned: undefined, others: [] });
});

test("只允许用户在设备就绪时主动读取，运行、连接复查和并发请求不调用后端", async () => {
  const reader = new ClanReader();
  let reads = 0;
  const request = async () => { reads++; return report; };
  for (const phase of ["idle", "error", "connecting", "running"] as const) {
    reader.update({ phase }, "A", false);
    await reader.read(request);
  }
  reader.update({ phase: "ready", connectionFailures: 1 }, "A", false);
  await reader.read(request);
  reader.update({ phase: "ready" }, "A", true);
  await reader.read(request);
  reader.update({ phase: "ready" }, "A", false);
  assert.equal(reads, 0);
  await Promise.all([reader.read(request), reader.read(request)]);
  assert.equal(reads, 1);
  assert.equal(reader.report, report);
  assert.equal(reader.reading, false);
});

test("读取失败保留旧结果并提示，重读成功清除错误，断开后清空结果", async () => {
  const reader = new ClanReader();
  reader.update({ phase: "ready" }, "A", false);
  await reader.read(async () => report);
  await reader.read(async () => { throw new Error("未找到部落竞赛的挑战页"); });
  assert.equal(reader.report, report);
  assert.equal(reader.error, "未找到部落竞赛的挑战页");
  await reader.read(async () => ({ ...report, personal: 6800 }));
  assert.equal(reader.report?.personal, 6800);
  assert.equal(reader.error, "");
  reader.update({ phase: "idle" }, "A", false);
  assert.equal(reader.report, null);
});

test("切换设备、重新连接或启动挂机后不再接收上次读取的晚到结果", async () => {
  for (const action of ["change", "reconnect", "start"]) {
    const reader = new ClanReader();
    reader.update({ phase: "ready" }, "A", false);
    let finish!: (value: ClanGamesReport) => void;
    const pending = reader.read(() => new Promise(resolve => { finish = resolve; }));
    if (action === "reconnect") reader.update({ phase: "idle" }, "A", false);
    if (action === "start") reader.update({ phase: "running" }, "A", false);
    reader.update({ phase: "ready" }, action === "change" ? "B" : "A", false);
    await reader.read(async () => ({ ...report, personal: 9400 }));
    finish(report);
    await pending;
    assert.equal(reader.report?.personal, 9400);
  }
});
