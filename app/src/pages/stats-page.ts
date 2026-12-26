import type { MetricsSnapshot, Status } from "../api";
import { el } from "../dom";
import "./stats-page.css";

const number = new Intl.NumberFormat("zh-CN");
const signed = new Intl.NumberFormat("zh-CN", { signDisplay: "exceptZero" });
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

function hourlyReport(hours: NonNullable<MetricsSnapshot["hourly"]>) {
  if (!hours.length) return el("p", { text: "取得两次有效仓库读数后显示小时趋势。" });
  const peaks = [0, 1, 2].map(i => Math.max(1, ...hours.map(h => Math.abs(h.net[i] ?? 0))));
  const table = tableHead(["时段起点", "金币", "圣水", "黑油"]);
  const body = table.createTBody();
  for (const hour of [...hours].reverse()) {
    const row = body.insertRow();
    row.append(el("th", { text: hourTime.format(hour.hourMs), scope: "row" }));
    hour.net.forEach((net, i) => {
      const cell = row.insertCell();
      cell.textContent = net == null ? empty : signed.format(net);
      if (net) {
        const bar = el("span", { class: net < 0 ? "report-loss" : "report-gain", "aria-hidden": "true" });
        bar.style.width = `${Math.abs(net) / peaks[i] * 100}%`;
        cell.append(bar);
      }
    });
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
    const daily = el("details", { class: "card bordered report-block" });
    daily.append(el("summary", { text: "每日汇总" }), this.daily,
      el("p", { text: "本地保留最近 60 次已结束的挂机。跨日场次按开始日归入汇总，净增只合计有读数的资源。" }));
    const trend = el("section", { class: "card bordered report-block" });
    trend.append(el("h3", { text: "每小时净收益趋势" }), this.hourly,
      el("p", { text: "同列条长按本场最大绝对变化缩放。相邻读数之差计入后一次读取所在时段，保留最近 48 个有数据的时段。" }));
    this.element.prepend(header, this.historyWarning, daily);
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
      this.daily.replaceChildren(dailyReport(history));
    }
    const selected = history.find(item => item.startedAtMs === Number(this.picker.value));
    const data = selected ?? live ?? history[0];
    const hours = data?.hourly ?? [];
    const keyHours = JSON.stringify(hours);
    if (keyHours !== this.hoursKey) {
      this.hoursKey = keyHours;
      this.hourly.replaceChildren(hourlyReport(hours));
    }
    set(this.title, !data ? "等待首次挂机" : data.active ? "本次挂机" : selected ? "历史战果" : "上次挂机");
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
