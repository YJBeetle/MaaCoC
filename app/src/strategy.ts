// The positions are the strategy numbers in MC2 and MT1. Only append new presets.
export const STRATEGIES = ["spells-first", "units-first", "left-spread", "air-probe", "smart-spread"] as const;
export type Strategy = typeof STRATEGIES[number];

const names: Record<Strategy, string> = {
  "spells-first": "法术优先",
  "units-first": "兵种优先",
  "left-spread": "左侧分散投放",
  "air-probe": "气球探路",
  "smart-spread": "智能选边（试验）",
};

export const presetHints: Record<Strategy, string> = {
  "spells-first": "先施法，再从左侧集中出兵",
  "units-first": "从左侧集中出兵，最后施法",
  "left-spread": "兵种分三路，战车和英雄从中路跟进",
  "air-probe": "气球在左侧探路，主力随后分散投放",
  "smart-spread": "缩小后按仓库分布选边，判断不清时从左侧分散投放",
};

export function presetName(strategy: Strategy): string {
  return names[strategy];
}

export function planLabel(strategy: Strategy, custom: boolean, customLabel = "自定义战术"): string {
  const preset = presetName(strategy);
  if (!custom) return preset;
  return `${customLabel} · ${preset}${strategy === "smart-spread" ? "未启用" : ""}`;
}
