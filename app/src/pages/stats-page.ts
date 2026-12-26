import type { MetricsSnapshot, Status } from "../api";
import { el } from "../dom";
import "./stats-page.css";
import { sessionTrend } from "./session-trend.ts";

const number = new Intl.NumberFormat("zh-CN");
const signed = new Intl.NumberFormat("zh-CN", { signDisplay: "exceptZero", maximumFractionDigits: 0 });
const empty = "—";

function duration(ms: number | null | undefined): string {
  if (ms == null) return empty;
  const seconds = Math.round(ms / 1000);
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map(value => String(value).padStart(2, "0")).join(":");
}

function eta(ms: number | null | undefined): string {
  if (ms == null) return empty;
  if (ms === 0) return "已满";
  const minutes = Math.ceil(ms / 60000);
  if (minutes < 60) return `约 ${minutes} 分钟`;
  if (minutes >= 1440) return `约 ${Math.ceil(minutes / 1440)} 天`;
  return `约 ${Math.floor(minutes / 60)} 小时${minutes % 60 ? ` ${minutes % 60} 分钟` : ""}`;
}

function counters(parent: HTMLElement, labels: string[]) {
  const list = el("dl", { class: "report-counters" });
  parent.append(list);
  return labels.map(text => {
    const cell = el("div");
    const value = el("dd", { text: empty });
    cell.append(el("dt", { text }), value);
    list.append(cell);
    return value;
  });
}

function set(node: HTMLElement, value: string) {
  if (node.textContent !== value) node.textContent = value;
}

type ReportState = { status: Status; history?: MetricsSnapshot[]; historyError?: string };
const sessionTime = new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium", timeStyle: "medium", hourCycle: "h23" });
const hourTime = new Intl.DateTimeFormat("zh-CN", {
  month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hourCycle: "h23",
});
const dayTime = new Intl.DateTimeFormat("zh-CN", { year: "numeric", month: "2-digit", day: "2-digit" });

function tableHead(labels: string[]) {
  const table = el("table");
  const row = table.createTHead().insertRow();
  for (const text of labels) row.append(el("th", { text, scope: "col" }));
  return table;
}

function dailyReport(history: MetricsSnapshot[]) {
  const days = new Map<string, { runs: number; battles: number; ms: number; gains: (number | null)[] }>();
  for (const run of history) {
    if (!run.startedAtMs || run.active) continue;
    const day = dayTime.format(run.startedAtMs);
    const entry = days.get(day) ?? { runs: 0, battles: 0, ms: 0, gains: [null, null, null] };
    entry.runs++;
    entry.battles += run.battles;
    entry.ms += run.elapsedMs;
    run.resources.forEach(({ net }, i) => {
      if (net != null) entry.gains[i] = (entry.gains[i] ?? 0) + net;
    });
    days.set(day, entry);
  }
  if (!days.size) return el("p", { text: "本次挂机结束后会自动加入每日汇总。" });
  const table = tableHead(["开始日期", "挂机次数", "回营局数", "总时长", "金币净增", "圣水净增", "黑油净增"]);
  const body = table.createTBody();
  for (const [day, entry] of days) {
    const row = body.insertRow();
    row.append(el("th", { text: day, scope: "row" }));
    for (const text of [String(entry.runs), String(entry.battles), duration(entry.ms),
      ...entry.gains.map(n => n == null ? empty : signed.format(n))]) row.insertCell().textContent = text;
  }
  return table;
}

function strategyName(run: MetricsSnapshot) {
  const labels = { "spells-first": "法术优先", "units-first": "兵种优先", "left-spread": "左侧分散投放", "air-probe": "气球探路" };
  if (!run.strategy) return "策略未记录";
  return run.customTactics ? `自定义 · ${labels[run.strategy]}` : labels[run.strategy];
}

function strategyReport(history: MetricsSnapshot[]) {
  type Group = { sessions: number; battles: number; elapsed: number; rates: { net: number; ms: number; samples: number }[] };
  const groups = new Map<string, Group>();
  let unknown = 0;
  for (const run of history) {
    if (run.active) continue;
    if (!run.strategy) {
      unknown++;
      continue;
    }
    const key = strategyName(run);
    const group = groups.get(key) ?? {
      sessions: 0, battles: 0, elapsed: 0, rates: Array.from({ length: 3 }, () => ({ net: 0, ms: 0, samples: 0 })),
    };
    group.sessions++;
    group.battles += run.battles;
    group.elapsed += run.elapsedMs;
    // Warehouse samples have independent timestamps. Weight each resource
    // by its own valid observation interval, not by the full session uptime.
    run.resources.forEach(({ net, observedMs }, i) => {
      if (net == null || !observedMs || observedMs <= 0) return;
      const rate = group.rates[i];
      rate.ms += observedMs;
      rate.net += net;
      rate.samples++;
    });
    groups.set(key, group);
  }
  const content = document.createDocumentFragment();
  if (groups.size) {
    const table = tableHead(["投放策略", "场次", "回营", "挂机时长", "金币 / 时", "圣水 / 时", "黑油 / 时"]);
    const body = table.createTBody();
    for (const [name, group] of groups) {
      const row = body.insertRow();
      row.append(el("th", { text: name, scope: "row" }));
      row.insertCell().textContent = number.format(group.sessions);
      row.insertCell().textContent = number.format(group.battles);
      row.insertCell().textContent = duration(group.elapsed);
      for (const rate of group.rates) {
        const cell = row.insertCell();
        if (!rate.samples) {
          cell.textContent = empty;
          continue;
        }
        cell.textContent = rate.ms < 60000 ? empty : signed.format(rate.net * 3600000 / rate.ms);
        cell.append(el("small", { text: `${rate.samples} 场 · ${duration(rate.ms)}` }));
      }
    }
    content.append(table);
  } else {
    content.append(el("p", { text: "结束一次挂机后即可对比不同投放策略的每小时净收益。" }));
  }
  if (unknown) content.append(el("p", { text: `有 ${unknown} 场历史记录未保存策略，已从对比中排除。` }));
  return content;
}

function sessionReport(history: MetricsSnapshot[], select: (id: number) => void) {
  const points = sessionTrend(history);
  if (!points.length) return el("p", { text: "结束一次挂机后显示场次趋势。" });
  const table = tableHead(["开始时间", "投放策略", "金币 / 时", "圣水 / 时", "黑油 / 时"]);
  const body = table.createTBody();
  for (const { run, rates, widths } of points.reverse()) {
    const row = body.insertRow();
    const heading = el("th", { scope: "row" });
    const jump = el("button", { type: "button", text: hourTime.format(run.startedAtMs), title: "查看场次详情" });
    jump.addEventListener("click", () => select(run.startedAtMs!));
    heading.append(jump);
    row.append(heading);
    row.insertCell().textContent = strategyName(run);
    rates.forEach((rate, i) => gainCell(row, rate, widths[i]));
  }
  return table;
}

function gainCell(row: HTMLTableRowElement, net: number | null, width: number) {
  const cell = row.insertCell();
  cell.textContent = net == null ? empty : signed.format(net);
  if (net) {
    const bar = el("span", { class: net < 0 ? "report-loss" : "report-gain", "aria-hidden": "true" });
    bar.style.width = width + "%";
    cell.append(bar);
  }
}

function hourlyReport(hours: NonNullable<MetricsSnapshot["hourly"]>) {
  if (!hours.length) return el("p", { text: "取得两次有效仓库读数后显示小时趋势。" });
  const peaks = [0, 1, 2].map(i => Math.max(1, ...hours.map(h => Math.abs(h.net[i] ?? 0))));
  const table = tableHead(["时段起点", "金币", "圣水", "黑油"]);
  const body = table.createTBody();
  for (const hour of [...hours].reverse()) {
    const row = body.insertRow();
    row.append(el("th", { text: hourTime.format(hour.hourMs), scope: "row" }));
    hour.net.forEach((net, i) => gainCell(row, net, Math.abs(net ?? 0) / peaks[i] * 100));
  }
  return table;
}

export class StatsPage {
  readonly element = el("div", { class: "column report" });
  private readonly title = el("h2");
  private readonly summary = counters(this.element, ["已回营", "运行时长", "平均搜索", "平均战斗"]);
  private readonly rank = el("div", { class: "report-rank" });
  private readonly rows: HTMLElement[][] = [];
  private readonly searches: HTMLElement[];
  private readonly checks: HTMLElement[];
  private readonly hint = el("p");
  private readonly ratio = el("p");
  private rankKey = "";
  private lastState?: ReportState;
  private readonly picker = el("select", { "aria-label": "查看挂机场次" });
  private readonly historyWarning = el("p", { class: "report-warning", role: "status" });
  private readonly sessions = el("div", { class: "report-scroll report-hourly report-sessions" });
  private readonly strategies = el("div", { class: "report-scroll report-strategies" });
  private readonly daily = el("div", { class: "report-scroll report-daily" });
  private readonly hourly = el("div", { class: "report-scroll report-hourly" });
  private archiveKey = "";
  private hoursKey = "";

  constructor() {
    const header = el("div", { class: "report-header" });
    header.append(this.title, this.picker);
    this.picker.addEventListener("change", () => {
      if (this.lastState) this.render(this.lastState);
    });
    const compare = el("details", { class: "card bordered report-block" });
    compare.append(el("summary", { text: "策略收益对比" }), this.strategies,
      el("p", { text: "按已结束场次的投放预设分组，同一预设下的自定义战术合并统计。各资源净增总和除以该资源首末有效读数的累计间隔，满 1 分钟后折算。未读到的场次不计入该资源。" }));
    const daily = el("details", { class: "card bordered report-block" });
    daily.append(el("summary", { text: "每日汇总" }), this.daily,
      el("p", { text: "本地保留最近 60 次已结束的挂机。跨日场次按开始日归入汇总，净增只合计有读数的资源。" }));
    const trend = el("section", { class: "card bordered report-block" });
    trend.append(el("h3", { text: "每小时净收益趋势" }), this.hourly,
      el("p", { text: "同列条长按本场最大绝对变化缩放。相邻读数之差计入后一次读取所在时段，保留最近 48 个有数据的时段。" }));
    const sessions = el("details", { class: "card bordered report-block" });
    sessions.append(el("summary", { text: "最近 12 场收益趋势" }), this.sessions,
      el("p", { text: "点击开始时间切换场次。每种资源按有效观测时间折算，少于 1 分钟显示横线。条长按各列最大绝对值缩放。" }));
    this.element.prepend(header, this.historyWarning, sessions, daily, compare);
    const resources = el("section", { class: "card bordered report-resources" });
    const table = el("table");
    table.createCaption().textContent = "仓库变化";
    const head = table.createTHead().insertRow();
    for (const text of ["资源", "净变化", "折算每小时", "预计满仓还需"]) head.append(el("th", { text, scope: "col" }));
    const body = table.createTBody();
    for (const [text, icon] of [["金币", "monetization_on"], ["圣水", "water_drop"], ["黑油", "invert_colors"]]) {
      const row = body.insertRow();
      const heading = el("th", { scope: "row" });
      heading.append(el("md-icon", { text: icon, "aria-hidden": "true" }), text);
      row.append(heading);
      this.rows.push([row.insertCell(), row.insertCell(), row.insertCell()]);
    }
    resources.append(table, this.hint);

    const search = el("section", { class: "card bordered report-block" });
    search.append(el("h3", { text: "对手筛选" }));
    this.searches = counters(search, ["共跳过", "收益不足", "战利品未读清", "战利品重读"]);
    search.append(this.ratio);

    const diagnostics = el("details", { class: "card bordered report-block" });
    diagnostics.append(el("summary", { text: "运行诊断" }));
    this.checks = counters(diagnostics, ["识别命中", "识别未中", "动作失败", "断线重试", "超时后恢复"]);
    diagnostics.append(
      el("p", { text: "未命中最多的节点 · 流水线会依次尝试多个分支，未命中也可能是正常情况。" }),
      this.rank,
    );
    this.element.append(resources, trend, search, diagnostics);
  }

  render(state: ReportState) {
    const { status, history = [], historyError } = state;
    this.lastState = state;
    set(this.historyWarning, historyError || "");
    const current = status.metrics;
    const live = current && (current.active || current.startedAtMs || current.elapsedMs) ? current : undefined;
    const archiveKey = JSON.stringify([live?.startedAtMs, live?.active, history.map(item => item.startedAtMs)]);
    if (archiveKey !== this.archiveKey) {
      this.archiveKey = archiveKey;
      const previous = this.picker.value;
      const latest = live ?? history[0];
      const label = latest?.active ? "当前" : "最近";
      const when = latest?.startedAtMs ? sessionTime.format(latest.startedAtMs) : "挂机";
      const older = history.filter(run => run.startedAtMs && run.startedAtMs !== latest?.startedAtMs);
      this.picker.replaceChildren(new Option(`${label} · ${when}`, ""),
        ...older.map(run => new Option(`${sessionTime.format(run.startedAtMs)} · ${run.battles} 局`, String(run.startedAtMs))));
      this.picker.hidden = !latest;
      this.picker.value = older.some(run => String(run.startedAtMs) === previous) ? previous : "";
      this.sessions.replaceChildren(sessionReport(history, id => {
        this.picker.value = id === latest?.startedAtMs ? "" : String(id);
        this.picker.dispatchEvent(new Event("change"));
        this.picker.focus();
      }));
      this.daily.replaceChildren(dailyReport(history));
      this.strategies.replaceChildren(strategyReport(history));
    }
    const selected = history.find(item => item.startedAtMs === Number(this.picker.value));
    const data = selected ?? live ?? history[0];
    const hours = data?.hourly ?? [];
    const keyHours = JSON.stringify(hours);
    if (keyHours !== this.hoursKey) {
      this.hoursKey = keyHours;
      this.hourly.replaceChildren(hourlyReport(hours));
    }
    const scope = data?.active ? "本次挂机" : selected ? "历史战果" : "上次挂机";
    set(this.title, data ? `${scope} · ${strategyName(data)}` : "等待首次挂机");
    set(this.summary[0], `${number.format(data?.battles ?? status.battles)} 局`);
    set(this.summary[1], duration(data?.elapsedMs ?? status.uptimeMs));
    set(this.summary[2], duration(data?.averageSearchMs));
    set(this.summary[3], duration(data?.averageBattleMs));
    this.rows.forEach(([net, rate, time], index) => {
      const gain = data?.resources[index];
      set(net, gain?.net == null ? empty : signed.format(gain.net));
      set(rate, gain?.perHour == null ? empty : signed.format(gain.perHour));
      set(time, eta(gain?.etaMs));
    });
    set(this.hint, data
      ? "按首末两次有效仓库读数计算，含采集和消耗。间隔满 1 分钟后折算每小时收益，按最近读数估算剩余时间。"
      : "开始挂机后自动统计。开启满仓检查可记录仓库变化，结束后自动保存战果。");
    const counts = data ? [data.skips, data.skips - data.unreadableSkips, data.unreadableSkips, data.retries] : [];
    this.searches.forEach((node, i) => set(node, number.format(counts[i] ?? 0)));
    const attempts = data?.lootAttempts ?? 0;
    const reads = data?.lootReads ?? 0;
    set(this.ratio, attempts
      ? `战利品 OCR 读全率 ${(100 * reads / attempts).toFixed(1)}% · ${number.format(attempts)} 次读取中有 ${number.format(reads)} 次读全三项资源，含重试。`
      : "暂无战利品 OCR 记录。开启收益筛选后统计三项资源的读全率。");
    const checks = data ? [data.hits, data.misses, data.failures, data.reconnects, data.recoveries] : [];
    this.checks.forEach((node, i) => set(node, number.format(checks[i] ?? 0)));
    const rank = data?.topMisses ?? [];
    const key = JSON.stringify(rank);
    if (key === this.rankKey) return;
    this.rankKey = key;
    this.rank.replaceChildren(...rank.map(([name, count]) => {
      const row = el("div");
      row.append(el("code", { text: name }), el("span", { text: number.format(count) }));
      return row;
    }));
    if (!rank.length) this.rank.textContent = "暂无记录";
  }
}
