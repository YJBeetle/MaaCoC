import type { MetricsSnapshot } from "../api";

type Run = Pick<MetricsSnapshot, "active" | "startedAtMs" | "resources">;

export function sessionTrend<T extends Run>(history: T[]) {
  const sessions = history.filter(run => !run.active && run.startedAtMs)
    .sort((a, b) => a.startedAtMs! - b.startedAtMs!).slice(-12);
  const points = sessions.map(run => ({
    run,
    rates: [0, 1, 2].map(i => {
      const resource = run.resources[i];
      const ms = resource?.observedMs;
      return ms && ms >= 60000 && resource.net != null ? resource.net * 3600000 / ms : null;
    }),
  }));
  const peaks = [0, 1, 2].map(i => Math.max(1, ...points.map(p => Math.abs(p.rates[i] ?? 0))));
  return points.map(({ run, rates }) => ({
    run, rates, widths: rates.map((rate, i) => rate == null ? 0 : Math.abs(rate) / peaks[i] * 100),
  }));
}
