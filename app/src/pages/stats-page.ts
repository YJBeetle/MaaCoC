import type { Status } from "../api";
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

  constructor() {
    this.element.prepend(this.title);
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
    this.element.append(resources, search, diagnostics);
  }

  render({ status }: { status: Status }) {
    const data = status.metrics;
    const started = data && (data.active || data.elapsedMs > 0);
    set(this.title, !started ? "等待首次挂机" : data.active ? "本次挂机" : "上次挂机");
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
    set(this.hint, started
      ? "按首末两次有效仓库读数计算，含采集和消耗。间隔满 1 分钟后折算每小时收益，按最近读数估算剩余时间。"
      : "开始挂机后自动统计。开启满仓检查可记录仓库变化，每次开始挂机会重置战果。");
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
