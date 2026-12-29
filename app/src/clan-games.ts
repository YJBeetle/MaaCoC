import type { ClanGamesReport, ClanGamesStatus, Status } from "./api";

export function clanTime(report: ClanGamesReport, now: number) {
  if (report.remainingMinutes == null) return { label: "未识别", expired: false };
  const elapsed = Math.max(0, now - report.readAt);
  const minutes = report.remainingMinutes - Math.floor(elapsed / 60_000);
  if (minutes <= 0) return { label: "预计已结束", expired: true };
  const hours = Math.floor(minutes / 60);
  const label = [hours && `${hours} 小时`, minutes % 60 && `${minutes % 60} 分钟`].filter(Boolean).join(" ");
  return { label, expired: false };
}

export function clanProgress(value: number | null, goal: number | null) {
  if (value == null || goal == null || goal <= 0) return null;
  return { percent: Math.max(0, Math.min(100, 100 * value / goal)), missing: Math.max(0, goal - value) };
}

/** Keep the observed screen order after the single pinned challenge. */
export function clanTasks(report: ClanGamesReport, stale: boolean) {
  const tasks = report.tasks;
  const pinned = stale ? undefined : tasks.find(task => task.active) ?? tasks.find(task => task.recommended);
  return { pinned, others: pinned ? tasks.filter(task => task !== pinned) : tasks };
}

type ClanState = Pick<Status, "phase" | "connectionFailures" | "taskKind"> & Partial<Pick<Status, "clanGamesStatus">>;

function farming(status: ClanState) {
  return status.phase === "running" && (!status.taskKind || status.taskKind === "farming");
}

export function clanRunSummary(status: ClanState, enabled: boolean) {
  if (!enabled || status.taskKind === "readArmy" || status.taskKind === "applyArmy") return "";
  if (!farming(status)) return "挂机时自动推进";
  if (status.connectionFailures) return "等待设备恢复连接";
  return status.clanGamesStatus?.message.trim() || "回营后自动检查挑战";
}

// Slots change after scrolling or accepting a challenge. Never infer the icon
// of a different task from its screen coordinates.
function withManualIcons(report: ClanGamesReport, manual: ClanGamesReport | null) {
  if (!manual) return report;
  const tasks = report.tasks.map(task => {
    if (task.icon || !task.title.trim() || task.title.includes("未识别")) return task;
    const match = manual.tasks.find(other => other.icon && other.title === task.title);
    return match ? { ...task, icon: match.icon } : task;
  });
  return { ...report, tasks };
}

export class ClanReader {
  report: ClanGamesReport | null = null;
  private manual: ClanGamesReport | null = null;
  automatic: ClanGamesStatus | null = null;
  fromAutomation = false;
  enabled = false;
  advancing = false;
  saving: boolean | null = null;
  private busy = false;
  error = "";
  reading = false;
  block = "请先连接设备";
  private device: string | null = null;
  private generation = 0;

  get toggleLocked() { return this.busy || this.reading || this.saving !== null; }

  async changeAuto(enabled: boolean, persist: (value: boolean) => Promise<void>) {
    if (this.toggleLocked || enabled === this.enabled) return;
    this.saving = enabled;
    try {
      await persist(enabled);
    } finally {
      // update() receives the actual stored value, including after a failed save.
      this.saving = null;
    }
  }

  update(status: ClanState, device: string | null, busy: boolean, enabled = false) {
    this.busy = busy || status.phase === "running" || status.phase === "connecting" || !!status.connectionFailures;
    this.enabled = enabled;
    this.advancing = enabled && farming(status) && !status.connectionFailures;
    const connected = status.phase === "ready" || status.phase === "running";
    if (this.device !== device || (!connected && (this.reading || this.report || this.error || this.automatic))) {
      this.generation++;
      this.report = null;
      this.manual = null;
      this.automatic = null;
      this.fromAutomation = false;
      this.error = "";
      this.reading = false;
      this.device = device;
    } else if (this.reading && status.phase === "running") {
      this.generation++;
      this.reading = false;
    }
    const next = connected && enabled && status.clanGamesStatus;
    if (next && (!this.automatic || next.updatedAt > this.automatic.updatedAt)) {
      this.automatic = next;
      const report = next.report;
      if (report && (!this.report || report.readAt > this.report.readAt)) {
        this.report = withManualIcons(report, this.manual);
        this.fromAutomation = true;
        this.error = "";
      }
    } else if (!next) {
      this.automatic = null;
    }
    this.block = status.phase === "connecting" ? "正在连接设备"
      : !connected ? "请先连接设备"
      : status.connectionFailures ? "设备连接不稳定，请等连接恢复"
      : status.phase === "running" ? "请先停止正在运行的任务"
      : busy ? "请等待当前操作结束" : "";
  }

  async read(request: () => Promise<ClanGamesReport>) {
    if (this.reading || this.block || this.saving !== null) return;
    const generation = this.generation;
    this.reading = true;
    this.error = "";
    try {
      const report = await request();
      if (generation === this.generation) {
        this.report = this.manual = report;
        this.fromAutomation = false;
      }
    } catch (error) {
      if (generation === this.generation) this.error = (error instanceof Error ? error.message : String(error)) || "读取失败";
    } finally {
      if (generation === this.generation) this.reading = false;
    }
  }
}
