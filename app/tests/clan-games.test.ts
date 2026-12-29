import assert from "node:assert/strict";
import test from "node:test";
import { DEFAULT_SETTINGS, type ClanChallenge, type ClanGamesReport } from "../src/api.ts";
import { ClanReader, clanProgress, clanRunSummary, clanTasks, clanTime } from "../src/clan-games.ts";
import { mergeSettings } from "../src/session.ts";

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

test("竞赛默认关闭，开启只修改竞赛开关，离线可设置，保存时互斥且不会主动读取", async () => {
  const reader = new ClanReader();
  assert.equal(DEFAULT_SETTINGS.autoClanGames, false);
  reader.update({ phase: "idle" }, null, false, false);
  const writes: boolean[] = [];
  await reader.changeAuto(true, async enabled => {
    writes.push(enabled);
    assert.equal(reader.saving, true);
    assert.equal(reader.toggleLocked, true);
    await reader.changeAuto(true, async () => assert.fail("重复写入"));
    reader.update({ phase: "ready" }, "A", false, false);
    await reader.read(async () => assert.fail("保存时手读"));
    const next = mergeSettings(DEFAULT_SETTINGS, { autoClanGames: enabled });
    assert.deepEqual(next, { ...DEFAULT_SETTINGS, autoClanGames: true });
    reader.update({ phase: "ready" }, "A", false, next.autoClanGames);
  });
  assert.deepEqual(writes, [true]);
  assert.equal(reader.enabled, true);
  assert.equal(reader.saving, null);
  assert.equal(reader.report, null);
  await assert.rejects(reader.changeAuto(false, async () => { throw new Error("设置写入失败"); }), /设置写入失败/);
  assert.equal(reader.enabled, true);
  assert.equal(reader.toggleLocked, false);
});

test("挂机、配卡、连接、重试和读取竞赛期间均不能切换自动推进", async () => {
  const reader = new ClanReader();
  const change = () => reader.changeAuto(true, async () => assert.fail("操作冲突"));
  for (const status of [{ phase: "connecting" }, { phase: "running", taskKind: "readArmy" },
    { phase: "running", taskKind: "farming" }, { phase: "ready", connectionFailures: 1 }] as const) {
    reader.update(status, "A", false);
    await change();
  }
  reader.update({ phase: "ready" }, "A", true);
  await change();
  reader.update({ phase: "ready" }, "A", false);
  await reader.read(async () => { await change(); return report; });
  assert.equal(reader.toggleLocked, false);
});

test("自动进度更新复用同名任务图标，换位不串图，重复轮询不重建列表", async () => {
  const reader = new ClanReader();
  reader.update({ phase: "ready" }, "A", false, true);
  await reader.read(async () => ({ ...report, tasks: [{ ...task, icon: "tower" }] }));
  const active = { ...task, slot: 2, active: true, progress: "1/5" };
  const auto = { ...report, readAt: 11_000, tasks: [{ ...task, title: "摧毁兵营" }, active] };
  const status = { phase: "running", taskKind: "farming",
    clanGamesStatus: { updatedAt: 12_000, message: "已接取挑战", report: auto } } as const;
  reader.update(status, "A", false, true);
  assert.equal(reader.advancing, true);
  assert.equal(reader.fromAutomation, true);
  assert.equal(reader.report?.tasks[0].icon, null);
  assert.equal(reader.report?.tasks[1].icon, "tower");
  assert.equal(reader.report?.tasks[1].progress, "1/5");
  assert.equal(active.icon, null);
  const first = reader.report;
  reader.update(structuredClone(status), "A", false, true);
  assert.equal(reader.report, first);
  reader.update({ ...status, clanGamesStatus: { updatedAt: 13_000, message: "下次回营检查", report: null } }, "A", false, true);
  assert.equal(reader.report, first);
  reader.update(status, "A", false, true);
  assert.equal(reader.automatic?.message, "下次回营检查");
  reader.update({ ...status, phase: "idle" }, "A", false, true);
  assert.equal(reader.automatic, null);
  assert.equal(reader.report, null);
  reader.update(status, "B", false, true);
  assert.equal(reader.report?.tasks[1].icon, null);
});

test("自动推进结束后可以手读，旧的自动报告不会覆盖较新的手读结果", async () => {
  const reader = new ClanReader();
  const clanGamesStatus = { message: "检查完成", updatedAt: 20_000, report };
  reader.update({ phase: "running", clanGamesStatus }, "A", false, true);
  await reader.read(async () => assert.fail("挂机时手读"));
  assert.equal(reader.report, report);
  reader.update({ phase: "ready", clanGamesStatus }, "A", false, true);
  const fresh = { ...report, readAt: 22_000, personal: 7400 };
  await reader.read(async () => fresh);
  reader.update({ phase: "ready", clanGamesStatus: { ...clanGamesStatus, updatedAt: 23_000 } }, "A", false, true);
  assert.equal(reader.report, fresh);
  assert.equal(reader.fromAutomation, false);
  reader.update({ phase: "ready" }, "B", false, true);
  assert.equal(reader.report, null);
});

test("挂机摘要仅在开启时显示，切换配卡和断线时不误报上次竞赛状态", () => {
  const running = { phase: "running", clanGamesStatus: { message: "已接取摧毁兵营", updatedAt: 10_000, report } } as const;
  assert.equal(clanRunSummary(running, false), "");
  assert.equal(clanRunSummary(running, true), "已接取摧毁兵营");
  assert.equal(clanRunSummary({ ...running, taskKind: "applyArmy" }, true), "");
  assert.equal(clanRunSummary({ ...running, phase: "ready" }, true), "挂机时自动推进");
  assert.equal(clanRunSummary({ ...running, connectionFailures: 1 }, true), "等待设备恢复连接");
  assert.equal(clanRunSummary({ ...running, clanGamesStatus: null }, true), "回营后自动检查挑战");
});
