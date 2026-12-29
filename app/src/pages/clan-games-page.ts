import type { ClanChallenge, ClanGamesReport } from "../api";
import { ClanReader, clanProgress, clanTasks, clanTime } from "../clan-games";
import { el } from "../dom";
import "./clan-games-page.css";

const format = new Intl.NumberFormat("zh-CN");
const time = new Intl.DateTimeFormat("zh-CN", { hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });
const guide = "在手机上打开「部落竞赛 → 挑战」，等任务卡片显示完整后点击「读取竞赛」。";

function icon(name: string) {
  return el("md-icon", { text: name, "aria-hidden": "true" });
}

function metric(title: string, value: number | null, goal: number | null) {
  const column = el("div");
  const label = el("div", { class: "clan-caption", text: title });
  const score = el("strong", { text: value == null ? "未识别" : format.format(value) });
  if (goal != null && goal > 0) score.append(el("small", { text: " / " + format.format(goal) }));
  else if (value != null) score.append(el("small", { text: " · 目标未识别" }));
  const progress = clanProgress(value, goal);
  if (progress) {
    label.append(el("span", { text: progress.missing ? `还差 ${format.format(progress.missing)}` : "已达标" }));
    const track = el("div", { class: "clan-track", role: "progressbar", "aria-label": title,
      "aria-valuenow": String(progress.percent), "aria-valuetext": score.textContent! });
    const fill = el("span");
    fill.style.width = progress.percent + "%";
    track.append(fill);
    column.append(label, score, track);
  } else {
    column.append(label, score);
  }
  return column;
}

function taskRow(task: ClanChallenge, pinned: boolean) {
  const row = el("li", { class: pinned ? "clan-task is-pinned" : "clan-task" });
  const badge = el("div", { class: "clan-icon", title: `画面第 ${task.slot} 项` });
  const fallback = el("span", { text: String(task.slot) });
  if (task.icon) {
    const image = el("img", { src: "data:image/png;base64," + task.icon, alt: "" });
    image.onerror = () => image.replaceWith(fallback);
    badge.append(image);
  } else badge.append(fallback);
  const text = el("div");
  const heading = el("h3");
  if (pinned) heading.append(el("span", { class: "clan-tag", text: task.active ? "正在挑战" : "推荐" }));
  heading.append(task.title || `挑战 ${task.slot} · 名称未识别`);
  text.append(heading);
  if (task.description) text.append(el("p", { text: task.description }));
  if (pinned && task.reason) text.append(el("p", { class: "clan-reason", text: task.reason }));
  const score = el("div", { class: "clan-points" });
  if (task.progress) score.append(el("span", { text: "进度 " + task.progress }));
  if (task.points != null) score.append(el("strong", { text: format.format(task.points) + " 分" }));
  else if (!task.progress) score.append(el("span", { text: "积分未识别" }));
  row.append(badge, text, score);
  return row;
}

/** Rendering and navigating the tab never issue a phone command. */
export class ClanGamesPage {
  readonly element = el("div", { class: "clan-games column" });
  private readonly reader = new ClanReader();
  private readonly auto = el("md-switch", { id: "auto-clan-games", "aria-label": "挂机时自动推进",
    "aria-describedby": "clan-auto-hint" }) as HTMLElement & { selected: boolean };
  private readonly hint = el("span", { id: "clan-auto-hint" });
  private readonly read = el("md-outlined-button", { id: "read-clan-games" });
  private readonly label = el("span");
  private readonly notice = el("div", { class: "clan-notice", role: "status" });
  private readonly body = el("div", { class: "clan-content" });
  private rendered: ClanGamesReport | null = null;
  private key = "";

  constructor(request: () => Promise<ClanGamesReport>, persist: (enabled: boolean) => Promise<void>) {
    const toolbar = el("div", { class: "clan-toolbar" });
    const automatic = el("div", { class: "clan-auto" });
    const title = el("div", { class: "clan-auto-title" });
    title.append(el("h3", { text: "挂机时自动推进" }), this.hint);
    automatic.append(title, el("p", { text: "沿用配兵、收益筛选和满仓设置。不花宝石，不放弃未过期挑战。" }));
    this.auto.addEventListener("change", async () => {
      const pending = this.reader.changeAuto(this.auto.selected, persist);
      this.render();
      await pending;
      this.render();
    });
    this.read.append(el("md-icon", { slot: "icon", text: "document_scanner", "aria-hidden": "true" }), this.label);
    this.read.addEventListener("click", async () => {
      const pending = this.reader.read(request);
      this.render();
      await pending;
      this.render();
    });
    const manual = el("div", { class: "clan-manual" });
    manual.append(el("p", { text: "手动读取不接取或刷新挑战" }),
      el("p", { text: "临时切换到 1080×1920，读完恢复" }));
    toolbar.append(this.auto, automatic, manual, this.read);
    this.element.append(toolbar, this.notice, this.body);
  }

  update(...args: Parameters<ClanReader["update"]>) {
    this.reader.update(...args);
  }

  render() {
    const { report, block, reading, error, enabled, saving, advancing, automatic, fromAutomation, toggleLocked } = this.reader;
    const clock = report && clanTime(report, Date.now());
    const selected = saving ?? enabled;
    if (this.auto.selected !== selected) this.auto.selected = selected;
    const message = advancing ? automatic?.message || "回到村庄后会自动查看挑战。" : "";
    const current = fromAutomation && automatic?.report?.readAt === report?.readAt;
    const key = JSON.stringify([block, reading, error, clock?.label, selected, saving, toggleLocked, advancing, message, fromAutomation, current]);
    if (this.rendered === report && this.key === key) return;
    this.rendered = report;
    this.key = key;
    this.auto.toggleAttribute("disabled", toggleLocked);
    this.hint.textContent = saving !== null ? "正在保存…"
      : advancing ? "挂机中 · 回营检查挑战"
      : enabled ? "在「挂机」点「开始刷资源」，无需先读取"
      : "开启后回营接取，完成后再接";
    this.hint.classList.toggle("is-enabled", selected);
    this.read.toggleAttribute("disabled", reading || !!block || saving !== null);
    this.read.title = block || "仅识别手机当前显示的挑战";
    this.read.setAttribute("aria-busy", String(reading));
    this.label.textContent = reading ? "正在读取…" : "读取竞赛";
    const unavailable = advancing ? "" : block;
    const retry = error.replace(/[。.]$/, "") + (error.includes("挑战") ? "。" : "。请保持「部落竞赛 → 挑战」页打开后重试。");
    this.notice.classList.toggle("is-error", !!error && !advancing);
    this.notice.textContent = report && error && !advancing ? retry + "下方保留上次读取结果。"
      : report && unavailable ? unavailable + "，下方为上次读取结果。"
      : clock?.expired ? "上次读取的倒计时已结束，请重新读取确认竞赛状态。" : "";
    if (!report || !clock) {
      const empty = el("section", { class: "clan-empty card bordered", role: "status" });
      const heading = unavailable || (advancing ? "正在推进部落竞赛" : reading ? "正在识别挑战" : error ? "读取竞赛失败"
        : enabled ? "已开启自动推进" : "尚未读取竞赛");
      const hint = message || (reading ? "请保持手机停留在「挑战」页。" : error && !block ? retry
        : enabled ? "挂机时回营自动接取挑战，完成后再接下一项。" : guide);
      empty.append(icon(unavailable ? "phonelink" : error && !advancing ? "warning_amber" : "emoji_events"),
        el("h2", { text: heading }), el("p", { text: hint }));
      if (enabled && !advancing && !reading && !error) empty.append(el("p", { text: guide }));
      this.body.replaceChildren(empty);
      return;
    }

    const summary = el("section", { class: "clan-summary card bordered", "aria-label": "竞赛进度" });
    const countdown = el("div");
    const caption = el("div", { class: "clan-caption", text: "剩余时间" });
    caption.prepend(icon("schedule"));
    countdown.append(caption, el("strong", { text: clock.label }));
    summary.append(countdown, metric("个人积分", report.personal, report.personalGoal), metric("部落积分", report.clan, report.clanGoal));
    const section = el("section", { class: "clan-board" });
    const header = el("div", { class: "clan-board-heading" });
    const stale = clock.expired || !!unavailable || reading || (advancing ? !current : !!error);
    const source = stale ? "上次读取" : fromAutomation ? "挂机读取" : "本屏挑战";
    header.append(el("h2", { text: source + " · " + report.tasks.length + " 项" }),
      el("p", { text: "读取于 " + time.format(report.readAt) + (block ? "" : " · 滑动列表后可重新读取") }));
    section.append(header);
    if (message || (report.note && !stale)) section.append(el("p", { class: "clan-note", text: message || report.note }));
    if (report.tasks.length) {
      const list = el("ul");
      const { pinned, others } = clanTasks(report, stale);
      if (pinned) list.append(taskRow(pinned, true));
      for (const item of others) list.append(taskRow(item, false));
      section.append(list);
    } else {
      const empty = el("div", { class: "clan-empty card bordered" });
      empty.append(el("h3", { text: "未识别到完整的挑战卡片" }));
      if (!advancing) empty.append(el("p", { text: guide }));
      section.append(empty);
    }
    this.body.replaceChildren(summary, section);
  }
}
