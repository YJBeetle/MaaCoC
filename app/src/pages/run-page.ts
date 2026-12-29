import type { Frame, NodeEvent, Settings, Status } from "../api";
import { eventLabel, eventValue, formatUptime } from "../api";
import { el } from "../dom";
import { DevicePreview } from "../device-preview";
import { BattlePanel, placementSummary, runStage, strategyLabel } from "../battle-panel";
import { clanRunSummary } from "../clan-games";
import "./run-page.css";

interface RunPageState {
  frame: Frame | null;
  status: Status;
  settings: Settings;
  events: NodeEvent[];
  sizeBusy: boolean;
  runAction: "starting" | "stopping" | null;
}

const names = ["金币", "圣水", "黑油"];
const format = new Intl.NumberFormat("zh-CN");
const change = new Intl.NumberFormat("zh-CN", { maximumFractionDigits: 0, signDisplay: "exceptZero" });

export class RunPage {
  private readonly battle = new BattlePanel();
  private state: RunPageState | null = null;
  private readonly preview = new DevicePreview();
  private readonly placement = el("div", { class: "run-placement", role: "status" });
  private placementKey = "";
  private readonly loot = el("div", { class: "opponent-loot" });
  private lootKey = "";
  private readonly resources = el("div", { class: "resource-readings" });
  private readonly timeline = el("div", { class: "timeline", id: "timeline" });
  private readonly fab = el("md-filled-button", { id: "fab" });
  private readonly actionLabel = el("span", { text: "开始刷资源" });
  private readonly overview = el("div", { class: "run-overview" });
  private readonly clan = el("div", { class: "run-clan", role: "status" });
  private readonly clanMessage = el("span");
  private readonly battles = el("span");
  private readonly income = el("div", { class: "run-income" });
  private incomeKey = "";
  private readonly stageLabel = el("strong");
  private readonly duration = el("span", { class: "run-duration" });
  private readonly strategy = el("span", { class: "run-strategy" });
  private readonly policy = el("span", { class: "run-policy" });
  private readonly logs = el("details", { class: "card timeline-card" });
  private readonly logCount = el("span", { class: "log-count" });
  private lastEvent: NodeEvent | undefined;
  private lastShowMisses = false;
  private resourceKey = "";
  private readonly resolution = el("span", { class: "run-resolution", id: "panel-size" });
  private readonly resetSize = el("md-text-button", { text: "恢复默认", "aria-label": "恢复默认分辨率" });
  private readonly actions = el("div", { class: "actions", id: "actions" });
  readonly element: HTMLElement;

  constructor(actions: { toggleRun: () => Promise<void>; changeScreenSize: (reset: boolean) => Promise<void> }) {
    this.fab.append(el("md-icon", { slot: "icon", text: "play_arrow" }), this.actionLabel);
    this.fab.addEventListener("click", () => void actions.toggleRun());
    const policy = el("div", { class: "run-plan" });
    policy.append(this.strategy, this.policy);
    const screen = el("div", { class: "run-screen" });
    screen.append(this.resolution, this.resetSize);
    this.resetSize.addEventListener("click", () => void actions.changeScreenSize(true));
    this.actions.append(this.fab, policy, screen);
    const overviewTop = el("div", { class: "run-overview-heading" });
    overviewTop.append(this.battles, this.duration);
    this.overview.append(this.stageLabel, overviewTop);
    this.clan.append(el("strong", { text: "竞赛" }), this.clanMessage);
    this.logs.addEventListener("toggle", () => { this.lastEvent = undefined; if (this.state) this.renderTimeline(this.state); });

    this.element = this.build();
  }

  clearPreview() {
    this.preview.clear();
  }

  dispose() {
    this.preview.dispose();
  }

  /** Keep action controls in place as connection and run status change. */
  render(state: RunPageState) {
    this.state = state;
    const phase = state.status.phase;
    const connected = phase === "ready" || phase === "running";
    const running = phase === "running";
    const pending = state.runAction !== null;
    const pendingLabel = state.runAction === "starting" ? "正在开始…" : "正在停止…";

    this.fab.toggleAttribute("disabled", !connected || pending || state.sizeBusy);
    this.fab.setAttribute("aria-busy", String(pending));
    const army = state.status.taskKind === "readArmy" || state.status.taskKind === "applyArmy";
    this.actionLabel.textContent = pending ? pendingLabel : running ? (army ? "停止配卡流程" : "停止刷资源") : "开始刷资源";
    const icon = this.fab.querySelector("md-icon");
    if (icon) icon.textContent = pending ? "hourglass_top" : running ? "stop" : "play_arrow";

    const metrics = state.status.metrics;
    const stage = state.status.connectionFailures ? "正在复查连接" : runStage(state.status, state.events);
    this.stageLabel.textContent = pending ? pendingLabel : stage;
    this.duration.textContent = formatUptime(running ? state.status.uptimeMs : metrics?.elapsedMs ?? 0);
    this.battles.textContent = running && army ? "配卡用时" : `已完成 ${metrics?.battles ?? state.status.battles} 局`;
    this.strategy.textContent = strategyLabel(state.settings);
    const { stopWhenFull, lootFilter } = state.settings;
    const filter = !lootFilter.enabled ? "不筛选收益" : stopWhenFull && lootFilter.adaptToStorage ? "按余量筛选" : "收益筛选已开启";
    this.policy.textContent = `${stopWhenFull ? "三项全满后停止" : "满仓停止未开启"} · ${filter}`;
    this.overview.classList.toggle("is-running", running);
    const clan = clanRunSummary(state.status, state.settings.autoClanGames);
    this.clan.hidden = !clan;
    if (this.clanMessage.textContent !== clan) this.clanMessage.textContent = this.clanMessage.title = clan;
    this.resolution.textContent = connected ? state.status.panel.split(" · ")[1] ?? "" : "";
    this.resolution.title = state.status.panel;
    this.resetSize.toggleAttribute("disabled", phase !== "ready" || pending || state.sizeBusy || !!state.status.connectionFailures);
    this.resetSize.title = running ? "停止任务后可恢复分辨率" : connected ? "恢复手机默认分辨率" : "请先连接手机";

    this.preview.render(state);
    this.battle.render(connected && !army && state.runAction !== "starting" ? state.status : {});
    this.renderTimeline(state);
    const placement = state.runAction === "starting" ? null : placementSummary(state.status, state.settings);
    this.placement.hidden = !placement;
    const placementKey = JSON.stringify(placement);
    if (placement && this.placementKey !== placementKey) {
      this.placement.replaceChildren(
        el("strong", { text: placement.heading }),
        el("span", { text: placement.counts, title: placement.coordinates }),
        el("span", { text: placement.reason }),
      );
    }
    this.placementKey = placementKey;
    const loot = state.status.latestLoot;
    this.loot.hidden = !loot;
    const showAdvice = state.settings.strategy !== "smart-spread" || state.settings.tactics.enabled;
    const lootKey = JSON.stringify([loot, showAdvice, lootFilter.adaptToStorage, stopWhenFull]);
    if (loot && this.lootKey !== lootKey) {
      this.lootKey = lootKey;
      const amounts = el("dl", { class: "loot-amounts" });
      names.forEach((name, i) => {
        const group = el("div");
        group.append(el("dt", { text: name }), el("dd", { text: loot.amounts?.[i].toLocaleString("zh-CN") ?? "—" }));
        const free = loot.room?.[i];
        const amount = loot.amounts?.[i];
        if (free != null && amount != null && (free === 0 || amount > free)) {
          group.append(el("dt", { text: free === 0 ? "已满" : "可存 " + format.format(free) }));
        }
        amounts.append(group);
      });
      const decision = {
        attack: "符合收益条件",
        skip: `条件未满足，跳过对手（连续 ${loot.skips}/${loot.maxSkips}）`,
        retry: "战利品暂未读清，正在重试",
        unreadable: `战利品未读清，跳过对手（连续 ${loot.skips}/${loot.maxSkips}）`,
        skipLimit: "达到连续跳过上限，停止搜索",
      }[loot.decision];
      this.loot.replaceChildren(
        el("div", { class: "loot-heading", text: "最近对手 · 可掠夺资源" }),
        amounts,
        el("div", { class: "loot-decision", text: decision }),
        ...(lootFilter.adaptToStorage && stopWhenFull && !loot.room
          ? [el("div", { class: "loot-decision", text: "余量未确认，按原门槛筛选" })] : []),
        ...(showAdvice && loot.advice ? [el("div", { class: "loot-decision",
          text: loot.advice.side ? `建议从${loot.advice.side === "left" ? "左" : "右"}侧进攻 · 仅供参考` : "方向不明确 · 仅供参考",
          title: loot.advice.reason + "。实际投放仍按当前战术执行。" })] : []),
      );
    }
    this.renderResources(state);
    const incomeKey = JSON.stringify(metrics?.resources ?? []);
    if (this.incomeKey !== incomeKey) {
      this.incomeKey = incomeKey;
      this.income.replaceChildren(el("span", { text: "资源" }), el("span", { text: "仓库净增" }), el("span", { text: "每小时" }));
      names.forEach((name, index) => {
        const resource = metrics?.resources[index];
        const amount = (n?: number | null) => el("span", { text: n == null ? "—" : change.format(n) });
        this.income.append(el("span", { text: name }), amount(resource?.net), amount(resource?.perHour));
      });
    }
  }

  private build(): HTMLElement {
    const grid = el("div", { class: "run-grid" });
    const left = el("div", { class: "run-left" });
    const card = el("div", { class: "card bordered grow preview-card" });
    card.appendChild(this.preview.element);
    left.append(card, this.battle.element, this.actions);

    const logHeading = el("summary");
    logHeading.append(el("span", { text: "详细日志" }), this.logCount, el("md-icon", { text: "expand_more" }));
    this.logs.append(logHeading, this.timeline);

    const right = el("div", { class: "run-right card bordered" });
    const summary = el("div", { class: "status-card" });
    summary.append(this.clan, this.placement, this.resources, this.loot, this.income);
    right.append(this.overview, summary);
    grid.append(left, right, this.logs);
    return grid;
  }

  private renderResources(state: RunPageState) {
    const key = JSON.stringify(state.status.resources);
    if (key === this.resourceKey) return;
    this.resourceKey = key;
    const rows = names.map((name, index) => {
      const reading = state.status.resources?.[index];
      const row = el("div", { class: "resource-row" });
      const hasValue = reading?.current != null;
      const nameNode = el("span", { class: "resource-name", text: name });
      row.append(nameNode, el("strong", { text: hasValue ? format.format(reading!.current!) : "—" }));
      const capacity = reading?.capacity;
      const percent = hasValue && capacity != null && capacity > 0 ? Math.min(100, reading!.current! / capacity * 100) : null;
      row.append(el("span", { class: "resource-percent", text: percent === null ? "" : `${Math.floor(percent * 10) / 10}%` }));
      if (percent !== null) {
        const meter = el("div", { class: "resource-meter", role: "progressbar", "aria-label": `${name}最近读数占容量比例`, "aria-valuemin": "0", "aria-valuemax": "100", "aria-valuenow": String(percent) });
        const fill = el("span"); fill.style.width = `${percent}%`;
        meter.append(fill); row.append(meter);
      }
      const meta = el("div", { class: "resource-meta" });
      const time = reading?.readAt == null ? "尚无读数" : new Date(reading.readAt * 1000).toLocaleTimeString("zh-CN", { hour12: false });
      meta.append(el("span", { text: capacity == null ? "容量未读取" : `容量 ${format.format(capacity)}` }),
        el("span", { class: "resource-time", text: reading ? time : "等待仓库检查", title: "最近成功读取数量的时间" }));
      const failures = [];
      if (reading?.currentFailed) failures.push(hasValue ? "数量读取失败，保留旧值" : "数量读取失败");
      if (reading?.capacityFailed) failures.push(capacity == null ? "容量读取失败" : "容量读取失败，保留旧值");
      row.append(meta);
      if (failures.length) row.append(el("span", { class: "resource-warning", text: failures.join("；") }));
      row.classList.toggle("read-failed", !!(reading?.currentFailed || reading?.capacityFailed));
      return row;
    });
    this.resources.replaceChildren(el("div", { class: "run-section-title", text: "仓库资源" }), ...rows);
  }

  private renderTimeline(state: RunPageState) {
    const visible = state.settings.showMisses ? state.events : state.events.filter((e) => e.error || e.kind === "action");
    this.logCount.textContent = visible.length ? `最近 ${Math.min(200, visible.length)} 条` : "暂无事件";
    if (!this.logs.open) return;
    const last = visible.at(-1);
    if (last && last === this.lastEvent && this.lastShowMisses === state.settings.showMisses) return;
    this.lastEvent = last; this.lastShowMisses = state.settings.showMisses;
    if (!visible.length) {
      this.timeline.replaceChildren(el("div", { class: "tl-empty", text: "尚无事件" }));
      return;
    }
    const stuck = this.timeline.scrollHeight - this.timeline.scrollTop - this.timeline.clientHeight < 40;
    const rows = visible.slice(-200).map((event) => {
      const row = el("div", { class: `tl-row${event.error ? " failed" : ""}` });
      const dot = el("span", { class: `dot ${event.error ? "failed" : event.kind === "action" ? "act" : event.hit ? "" : "miss"}` });
      row.append(
        el("span", { class: "t", text: event.at.toFixed(1) }),
        dot,
        el("span", { text: eventLabel(event) }),
        el("span", { class: "v", text: eventValue(event) }),
      );
      return row;
    });
    this.timeline.replaceChildren(...rows);
    if (stuck) this.timeline.scrollTop = this.timeline.scrollHeight;
  }
}
