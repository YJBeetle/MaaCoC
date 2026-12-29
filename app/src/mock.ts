import type { ClanGamesReport, EngineApi, Frame, NodeEvent, Settings, Status } from "./api";
import { DEFAULT_SETTINGS } from "./api";
import frameUrl from "../../tests/fixtures/frames/0003-FindUnit.png?url";
import catalog from "../../assets/army.json";

const previews = import.meta.glob<string>("../../assets/image/Army/**/*-preview.png", { eager: true, query: "?url", import: "default" });
const cards = catalog.map(card => ({ ...card, preview: previews[`../../assets/image/${card.preview}`] }));
const sampleArmy = { entries: [
  { id: "Unit/0_Barbarian", count: 20 }, { id: "Unit/1_Archer", count: 20 },
  { id: "Unit/3_Giant", count: 4 }, { id: "Spell/SpellLightning", count: 3 },
  { id: "Siege/WallWrecker", count: 1 },
] };

function sampleClanGames(mode: string | null): ClanGamesReport {
  const active = mode === "active";
  const unread = mode === "unread";
  // Eight complete cards are visible in each of the three captured boards.
  const first = active ? 0 : mode === "top" ? 1 : 5;
  const building = "常见建筑，普通刷资源可累计摧毁";
  const tasks: [string, string, number, string?][] = [
    ["家乡 · 摧毁建筑工人小屋", "累计摧毁 15 座建筑工人小屋", 600],
    ["夜世界 · 摧毁率", "累计摧毁率达到 200%", 200],
    ["家乡 · 摧毁部落城堡", "累计摧毁 1 座部落城堡", 200],
    ["家乡 · 摧毁迫击炮", "累计摧毁 4 座迫击炮", 150],
    ["家乡 · 摧毁金矿", "累计摧毁 10 座金矿", 300, building],
    ["夜世界 · 摧毁时光钟楼", "累计摧毁 2 座时光钟楼", 200],
    ["家乡 · 摧毁暗黑法术工厂", "累计摧毁 2 座暗黑法术工厂", 300],
    ["夜世界 · 摧毁空中炸弹发射器", "累计摧毁 2 座空中炸弹发射器", 300],
    ["家乡 · 摧毁兵营", "累计摧毁 16 座兵营", 600, building],
    ["家乡 · 胜利之星", "累计取得 3 星", 200, "沿用当前配兵，多场获星可累加"],
    ["家乡 · 摧毁实验室", "累计摧毁 4 座实验室", 600],
    ["夜世界 · 摧毁守卫岗哨", "累计摧毁 2 座守卫岗哨", 300],
    ["家乡 · 累计掠夺金币", "累计掠夺 800000 金币", 300, "沿用当前配兵，多场掠夺可累加"],
  ];
  return {
    readAt: Date.now() - (mode === "expired" ? 120_000 : 0),
    remainingMinutes: unread ? null : mode === "expired" ? 1 : active ? 889 : mode === "top" ? 676 : 679,
    personal: active ? 5600 : 6200, personalGoal: unread ? null : 10000,
    clan: unread ? null : active ? 42000 : 42600, clanGoal: 50000,
    note: unread ? "部分积分和时间未读清，请等画面稳定后重试。" : active ? "已有进行中的挑战，暂不推荐其他任务"
      : "优先推荐无需调整配兵和战术、可在家乡多次进攻中累计完成的高分任务",
    tasks: tasks.slice(first, first + 8).map(([title, description, points, reason], index) => {
      const current = active && index === 0;
      return {
        slot: index + 1, title, description, icon: null, points: unread && index === 1 ? null : points,
        active: current, progress: current ? "0/15" : null, recommended: title === "家乡 · 摧毁兵营",
        reason: current ? "继续当前挑战即可，不会切换任务" : active ? "" : reason ?? "",
      };
    }),
  };
}

/** Browser-only stand-in so the UI can be driven and asserted without a phone
    or a native window. Loaded only from a dev build. */

const SCRIPT: Array<Partial<NodeEvent> & { at: number; node: string; kind: string }> = [
  { at: 0.0, node: "Main", kind: "recognition", focus: "", hit: true, candidates: 0, filtered: 0, score: 0 },
  { at: 0.2, node: "Main", kind: "action" },
  { at: 2.9, node: "Exception", kind: "recognition", focus: "Exception!", hit: false, score: 0.105, candidates: 1, filtered: 0 },
  { at: 5.2, node: "AttackStart", kind: "recognition", focus: "AttackStart!", hit: true, score: 0.998, candidates: 4, filtered: 1, boxRect: [67, 586, 96, 74] },
  { at: 5.5, node: "AttackStart", kind: "action" },
  { at: 8.1, node: "FindMatch", kind: "recognition", focus: "FindMatch!", hit: true, score: 0.995, candidates: 2, filtered: 1, boxRect: [199, 502, 95, 31] },
  { at: 8.4, node: "FindMatch", kind: "action" },
  { at: 12.0, node: "FindUnit", kind: "recognition", focus: "FindUnit!", hit: true, score: 0.996, candidates: 52, filtered: 5, boxRect: [92, 594, 90, 118] },
  { at: 12.3, node: "FindUnit", kind: "action" },
  { at: 13.1, node: "DeployUnit", kind: "action" },
  { at: 14.0, node: "FindHero", kind: "recognition", focus: "FindHero!", hit: true, score: 0.962, candidates: 5, filtered: 1, boxRect: [794, 596, 86, 113] },
  { at: 14.4, node: "SkillHero", kind: "action" },
  { at: 41.2, node: "FindSpell", kind: "recognition", focus: "FindSpell!", hit: false, score: 0.794, candidates: 2, filtered: 0 },
  { at: 62.8, node: "WaitingEnd", kind: "recognition", focus: "", hit: true, score: 0.867, candidates: 2, filtered: 2, boxRect: [50, 511, 147, 52] },
  { at: 70.1, node: "ReturnHome", kind: "recognition", focus: "ReturnHome!", hit: true, score: 0.831, candidates: 2, filtered: 1, boxRect: [557, 583, 170, 76] },
  { at: 70.4, node: "ReturnHome", kind: "action" },
];

export function createMockApi(): EngineApi {
  let settings: Settings = { ...DEFAULT_SETTINGS };
  let clanReads = 0;
  const clanMode = new URLSearchParams(location.search).get("clan");
  settings.autoClanGames = new URLSearchParams(location.search).get("autoClanGames") === "1";
  function sampleClanStatus(): Status["clanGamesStatus"] {
    if (!settings.autoClanGames) return null;
    if (clanMode === "error") return { message: "未能读取挑战，下次回营重试", updatedAt: Date.now(), report: null };
    const report = sampleClanGames(clanMode ?? "active");
    const active = report.tasks.find(task => task.active);
    const message = active ? `正在挑战 · ${active.title} ${active.progress}` : "已检查挑战列表，等待确认";
    return { message, updatedAt: Date.now(), report };
  }
  const side = new URLSearchParams(location.search).get("placement");
  if (side === "left" || side === "right" || side === "fallback") settings.strategy = "smart-spread";
  function samplePlacement(): Status["placement"] {
    if (settings.strategy !== "smart-spread" || settings.tactics.enabled) return null;
    if (side === "fallback") return { side: null, warehouses: 2, points: [], reason: "两侧可见仓库数量相差不足两座" };
    return side === "left"
      ? { side, warehouses: 5, points: [[220, 230], [150, 310], [220, 390]], reason: "左侧有 3 座仓库靠近可投放位置" }
      : { side: "right", warehouses: 5, points: [[1060, 230], [1130, 310], [1060, 390]], reason: "右侧有 3 座仓库靠近可投放位置" };
  }
  if (new URLSearchParams(location.search).get("army") === "sample") settings.army = structuredClone(sampleArmy);
  let status: Status = { phase: "idle", detail: "", battles: 0, uptimeMs: 0, currentNode: "", panel: "", clanGamesStatus: null };
  if (new URLSearchParams(location.search).get("cards") === "sample") {
    status.cardsReadAt = Date.now();
    status.cardAdvice = { strategy: "units-first", reason: "先出兵，再用增益法术支援" };
    status.recognizedCards = cards.slice(0, 10).map((card, i) => ({
      id: card.id, name: card.name, icon: card.preview, score: 0.982, x: 91 + i * 96, count: i < 4 ? 11 - i : null,
    }));
  }
  if (new URLSearchParams(location.search).get("storage") === "sample") {
    const readAt = Date.now() / 1000 - 20;
    status.resources = [
      { current: 31000000, capacity: 31000000, readAt, currentFailed: false, capacityFailed: false },
      { current: 28410891, capacity: 31000000, readAt, currentFailed: false, capacityFailed: false },
      { current: 414851, capacity: 500000, readAt, currentFailed: false, capacityFailed: false },
    ];
  }
  // Dev-only layout case: old count, old capacity, and failure before any success.
  if (new URLSearchParams(location.search).get("storage") === "failed") {
    const readAt = Date.now() / 1000 - 120;
    status.resources = [
      { current: 499962, capacity: 500000, readAt, currentFailed: true, capacityFailed: false },
      { current: 31000000, capacity: 31000000, readAt, currentFailed: false, capacityFailed: true },
      { current: null, capacity: null, readAt: null, currentFailed: true, capacityFailed: true },
    ];
  }
  if (new URLSearchParams(location.search).get("metrics") === "sample") {
    settings.lootFilter = { ...settings.lootFilter, enabled: true };
    status.metrics = {
      strategy: settings.strategy, startedAtMs: Date.now() - 2460000,
      hourly: [{ hourMs: Math.floor(Date.now() / 3600000) * 3600000, net: [4176000, 5605456, 63720] }],
      active: true, elapsedMs: 2460000, battles: 14, averageSearchMs: 17400, averageBattleMs: 121000,
      lootReads: 31, lootAttempts: 38, skips: 19, unreadableSkips: 2, retries: 5, failures: 1, recoveries: 1, reconnects: 1,
      hits: 1789, misses: 3465, topMisses: [["FindNext", 121], ["FindUnit", 96], ["WaitingEnd", 81]],
      resources: [
        { observedMs: 2460000, net: 4176000, perHour: 6111220, etaMs: 0 },
        { observedMs: 2460000, net: 5605456, perHour: 8203106, etaMs: 1136247 },
        { observedMs: 2460000, net: 63720, perHour: 93249, etaMs: 3287381 },
      ],
    };
    status.latestLoot = { advice: { side: "right", reason: "可见仓库左 1 右 4，右侧有 3 座靠近候选点" }, amounts: [1586054, 909144, 7302], decision: "attack", skips: 0, maxSkips: 30 };
  }
  let cursor = 0;
  let clock = 0;

  // The marked top/bottom edges make portrait clipping visible in WebKit too.
  const portrait = new URLSearchParams(location.search).get("portrait") === "1";
  const portraitSvg = '<svg xmlns="http://www.w3.org/2000/svg" width="720" height="1600">' +
    '<rect width="720" height="1600" fill="#d8e9f4"/>' +
    '<path d="M0 0h720v120H0zM0 1480h720v120H0z" fill="#145377"/>' +
    '<g fill="white" font-family="sans-serif" font-size="56" text-anchor="middle">' +
    '<text x="360" y="80">TOP</text><text x="360" y="1560">BOTTOM</text></g>' +
    '<text x="360" y="800" text-anchor="middle" font-size="52">720 x 1600</text></svg>';
  const frame: Frame = portrait
    ? { dataUrl: `data:image/svg+xml;base64,${btoa(portraitSvg)}`, width: 720, height: 1600, landscape: false }
    : { dataUrl: frameUrl, width: 1280, height: 720, landscape: true };

  return {
    mode: "mock",
    async buildInfo() { return { version: "dev", revision: "mock", builtAt: Math.floor(Date.now() / 1000) }; },
    async listEvidence() {
      return new URLSearchParams(location.search).get("evidence") === "sample"
        ? [{ id: "sample", capturedAtMs: Date.now(), bytes: frame.dataUrl.length }] : [];
    },
    async readEvidence() { return frame.dataUrl; },
    async history() {
      const m = status.metrics;
      if (!m?.startedAtMs) return [];
      return ([m.strategy, "units-first"] as const).map((strategy, index) => ({ ...m, strategy, active: false, startedAtMs: m.startedAtMs! - (index + 1) * 86400000,
        hourly: m.hourly?.map(h => ({ ...h, hourMs: h.hourMs - (index + 1) * 86400000 })) }));
    },
    async devices() {
      return [{ label: "模拟设备", address: "preview" }];
    },
    async readClanGames() {
      const mode = clanMode;
      clanReads++;
      if (mode === "wrong") throw new Error("未找到完整的挑战卡片，请打开「部落竞赛 → 挑战」并关闭遮挡窗口");
      if (mode === "error" || (mode === "retry" && clanReads === 2)) throw new Error("截图超时");
      if (mode === "slow") await new Promise(resolve => setTimeout(resolve, 2000));
      return sampleClanGames(mode);
    },
    async recognizedCards() { return status.recognizedCards ?? []; },
    async analyzeBattle() { throw new Error("请在桌面客户端中分析截图。"); },
    async armyCards() { return cards; },
    async readArmy() {
      const resetFailed = new URLSearchParams(location.search).get("army") === "reset-error";
      status = { ...status, phase: "ready", armyReadComplete: true,
        detail: resetFailed ? "已读取手机卡组，恢复默认分辨率失败" : "已读取手机卡组" };
      return status;
    },
    async readArmyResult() {
      if (!status.armyReadComplete) throw new Error("没有可用的读卡结果");
      status = { ...status, armyReadComplete: false };
      settings = { ...settings, army: structuredClone(sampleArmy) };
      return settings;
    },
    async applyArmy() { status = { ...status, phase: "ready", armyReadComplete: false, detail: "配卡完成" }; return status; },
    async nodes() {
      return ["Main", "AttackLoop", "Launch"];
    },
    async settings() {
      return settings;
    },
    async paths() {
      return { logDir: "~/Library/Logs/com.maacoc.client" };
    },
    async saveSettings(next) {
      settings = next;
      return settings;
    },
    async connect() {
      status = {
        ...status,
        phase: settings.autoStart ? "running" : "ready",
        armyReadComplete: false,
        placement: settings.autoStart ? samplePlacement() : null,
        clanGamesStatus: settings.autoStart ? sampleClanStatus() : null,
        detail: "界面预览 · 模拟设备",
        panel: "物理 1080×2400 · 当前 1080×1920",
      };
      return status;
    },
    async disconnect() {
      status = { phase: "idle", detail: "", battles: 0, uptimeMs: 0, currentNode: "", panel: "", clanGamesStatus: null };
      cursor = 0;
      clock = 0;
      return status;
    },
    async setScreenSize(reset) {
      status = { ...status, panel: reset ? "物理 1080×2400 · 当前 1080×2400" : "物理 1080×2400 · 当前 1080×1920" };
    },
    async start() {
      // Exercise feedback during a slow native command without touching a phone.
      if (new URLSearchParams(location.search).get("slowRun") === "1") await new Promise(resolve => setTimeout(resolve, 8000));
      if (new URLSearchParams(location.search).get("startError") === "1") throw new Error("模拟启动失败，请重试");
      status = { ...status, phase: "running", taskKind: "farming", armyReadComplete: false, placement: samplePlacement(),
        clanGamesStatus: sampleClanStatus() };
      cursor = 0;
      clock = 0;
      return status;
    },
    async stop() {
      if (new URLSearchParams(location.search).get("slowRun") === "1") await new Promise(resolve => setTimeout(resolve, 8000));
      status = { ...status, phase: "ready", taskKind: null, placement: null };
      return status;
    },
    async status() {
      if (status.phase === "running") {
        clock += 0.25;
        status = { ...status, uptimeMs: (status.metrics?.elapsedMs ?? 0) + clock * 1000 };
      }
      return status;
    },
    async frame() {
      return status.phase === "idle" ? null : frame;
    },
    async events() {
      if (status.phase !== "running") return [];
      const batch = SCRIPT.slice(cursor, cursor + 2);
      cursor += batch.length;
      if (cursor >= SCRIPT.length) cursor = 0;
      // Mirror the shell: a new AttackStart action is a new battle, and the
      // status carries the node the run is currently sitting on.
      for (const item of batch) {
        if (item.kind === "action" && item.node === "AttackStart") status = { ...status, battles: status.battles + 1 };
        status = { ...status, currentNode: item.focus || item.node };
      }
      return batch.map((item) => ({
        at: item.at,
        wall: 0,
        recoId: 0,
        kind: item.kind as NodeEvent["kind"],
        node: item.node,
        focus: item.focus ?? "",
        hit: item.hit ?? false,
        boxRect: item.boxRect ?? null,
        score: item.score ?? 0,
        candidates: item.candidates ?? 0,
        filtered: item.filtered ?? 0,
        error: false,
      })) as NodeEvent[];
    },
  };
}
