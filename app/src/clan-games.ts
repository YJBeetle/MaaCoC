import type { ClanGamesReport, Status } from "./api";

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

export class ClanReader {
  report: ClanGamesReport | null = null;
  error = "";
  reading = false;
  block = "请先连接设备";
  private device: string | null = null;
  private generation = 0;

  update(status: Pick<Status, "phase" | "connectionFailures">, device: string | null, busy: boolean) {
    const connected = status.phase === "ready" || status.phase === "running";
    if (this.device !== device || (!connected && (this.reading || this.report || this.error))) {
      this.generation++;
      this.report = null;
      this.error = "";
      this.reading = false;
      this.device = device;
    } else if (this.reading && status.phase === "running") {
      this.generation++;
      this.reading = false;
    }
    this.block = status.phase === "connecting" ? "正在连接设备"
      : !connected ? "请先连接设备"
      : status.phase === "running" ? "请先停止正在运行的任务"
      : status.connectionFailures ? "设备连接不稳定，请等连接恢复"
      : busy ? "请等待当前操作结束" : "";
  }

  async read(request: () => Promise<ClanGamesReport>) {
    if (this.reading || this.block) return;
    const generation = this.generation;
    this.reading = true;
    this.error = "";
    try {
      const report = await request();
      if (generation === this.generation) this.report = report;
    } catch (error) {
      if (generation === this.generation) this.error = (error instanceof Error ? error.message : String(error)) || "读取失败";
    } finally {
      if (generation === this.generation) this.reading = false;
    }
  }
}
