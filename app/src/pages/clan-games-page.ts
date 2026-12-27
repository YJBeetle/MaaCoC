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

/** Rendering and navigating the tab only use the last local snapshot. */
export class ClanGamesPage {
  readonly element = el("div", { class: "clan-games column" });
  private readonly reader = new ClanReader();
  private readonly read = el("md-filled-button", { id: "read-clan-games" });
  private readonly label = el("span");
  private readonly stamp = el("span");
  private readonly notice = el("div", { class: "clan-notice", role: "status" });
  private readonly body = el("div", { class: "clan-content" });
  private rendered: ClanGamesReport | null = null;
  private key = "";

  constructor(request: () => Promise<ClanGamesReport>) {
    const toolbar = el("div", { class: "clan-toolbar" });
    this.read.append(el("md-icon", { slot: "icon", text: "document_scanner", "aria-hidden": "true" }), this.label);
    this.read.addEventListener("click", async () => {
      const pending = this.reader.read(request);
      this.render();
      await pending;
      this.render();
    });
    toolbar.append(el("p", { text: "读取时临时切换到 1080×1920，读完恢复。不接取或刷新挑战，不消耗宝石。" }), this.stamp, this.read);
    this.element.append(toolbar, this.notice, this.body);
  }

  update(...args: Parameters<ClanReader["update"]>) {
    this.reader.update(...args);
  }

  render() {
    const { report, block, reading, error } = this.reader;
    const clock = report && clanTime(report, Date.now());
    const key = JSON.stringify([block, reading, error, clock?.label]);
    if (this.rendered === report && this.key === key) return;
    this.rendered = report;
    this.key = key;
    this.read.toggleAttribute("disabled", reading || !!block);
    this.read.setAttribute("aria-busy", String(reading));
    this.label.textContent = reading ? "正在读取…" : "读取竞赛";
    this.stamp.textContent = report ? "读取于 " + time.format(report.readAt) : "";
    const retry = error.replace(/[。.]$/, "") + (error.includes("挑战") ? "。" : "。请保持「部落竞赛 → 挑战」页打开后重试。");
    this.notice.classList.toggle("is-error", !!error);
    this.notice.textContent = report && error ? retry + "下方保留上次读取结果。"
      : report && block ? block + "，下方为上次读取结果。"
      : clock?.expired ? "上次读取的倒计时已结束，请重新读取确认竞赛状态。" : "";
    if (!report || !clock) {
      const empty = el("section", { class: "clan-empty card bordered", role: "status" });
      const heading = block || (reading ? "正在识别挑战" : error ? "读取竞赛失败" : "尚未读取竞赛");
      const hint = reading ? "请保持手机停留在「挑战」页。" : error && !block ? retry : guide;
      empty.append(icon(block ? "phonelink" : error ? "warning_amber" : "emoji_events"),
        el("h2", { text: heading }), el("p", { text: hint }));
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
    const stale = clock.expired || !!error || !!block || reading;
    header.append(el("h2", { text: (stale ? "上次读取" : "本屏挑战") + " · " + report.tasks.length + " 项" }),
      el("p", { text: "在手机上滑动列表后可重新读取" }));
    section.append(header);
    if (report.note && !stale) section.append(el("p", { class: "clan-note", text: report.note }));
    if (report.tasks.length) {
      const list = el("ul");
      const { pinned, others } = clanTasks(report, stale);
      if (pinned) list.append(taskRow(pinned, true));
      for (const item of others) list.append(taskRow(item, false));
      section.append(list);
    } else {
      const empty = el("div", { class: "clan-empty card bordered" });
      empty.append(el("h3", { text: "未识别到完整的挑战卡片" }), el("p", { text: guide }));
      section.append(empty);
    }
    this.body.replaceChildren(summary, section);
  }
}
