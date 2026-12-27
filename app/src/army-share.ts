import type { ArmyCard, ArmyPlan, Settings, Strategy } from "./api";
import { cardName } from "./pages/army-tools.ts";
import { validateTactics } from "./tactics.ts";

export type SharedPlan = Pick<Settings, "strategy" | "tactics"> & { army?: ArmyPlan };
type FullPlan = Pick<Settings, "army" | "strategy" | "tactics">;

const ARMY = "MC2:";
const TACTICS = "MT1:";
const STRATEGIES: Strategy[] = ["spells-first", "units-first", "left-spread", "air-probe"];
const LABELS: Record<Strategy, string> = {
  "spells-first": "法术优先", "units-first": "兵种优先", "left-spread": "左侧分散投放", "air-probe": "气球探路",
};

export function presetName(strategy: Strategy): string { return LABELS[strategy]; }

// These indices are part of the share format: append new names, never reorder.
const NAMES: Record<string, string[]> = {
  e: ["SuperBarbarian", "SuperArcher", "SuperGiant", "SneakyGoblin", "SuperWallBreaker", "RocketBalloon", "SuperWizard", "SuperDragon", "InfernoDragon", "SuperMiner", "SuperYeti", "SuperMinion", "SuperHogRider", "SuperValkyrie", "SuperWitch", "IceHound", "SuperBowler"],
  s: ["SpellLightning", "SpellHealing", "SpellRage", "SpellJump", "SpellFreeze", "SpellClone", "SpellInvisibility", "SpellRecall", "SpellRevive", "SpellPoison", "SpellEarthquake", "SpellSpeed", "SpellSkeleton", "SpellBat", "SpellTotem", "SpellOvergrowth", "SpellIceBlock", "SpellAngry", "SpellHeroic"],
  q: ["BarchSquad"],
  v: ["WallWrecker", "BattleBlimp", "StoneSlammer", "SiegeBarracks", "LogLauncher", "FlameFlinger", "BattleDrill", "TroopLauncher", "SkyWagon"],
};

function cardCode(id: string): string | undefined {
  const [group, name, extra] = id.split("/");
  if (!name || extra !== undefined) return;
  const number = /^(\d+)_./.exec(name);
  if (group === "Unit" && number && Number.isSafeInteger(Number(number[1]))) return "u" + Number(number[1]).toString(36);
  const kind = group === "Unit" ? "e" : group === "Spell" ? "s" : group === "Siege" ? "v" : group === "Squad" ? "q" : "";
  const index = NAMES[kind]?.indexOf(name) ?? -1;
  return index >= 0 ? kind + index.toString(36) : undefined;
}

function requireCode(id: string): string {
  const code = cardCode(id);
  if (!code) throw new Error("卡牌尚未分配分享编号");
  return code;
}

function validateArmy(army: ArmyPlan) {
  const seen = new Set<string>();
  const groups = new Map<string, number>();
  for (const { id, count } of army.entries) {
    const code = requireCode(id);
    if (seen.has(code) || !Number.isInteger(count) || count < 1 || count > 400) {
      throw new Error("卡牌数量必须为 1～400，且不能重复");
    }
    seen.add(code);
    // Squads, super units and numbered units all use troop slots.
    const group = code[0] === "s" || code[0] === "v" ? code[0] : "u";
    const total = (groups.get(group) ?? 0) + 1;
    if (total > (group === "v" ? 3 : 6)) throw new Error("卡牌种类超过当前支持数量");
    groups.set(group, total);
  }
}

function checksum(text: string): string {
  let crc = 0xffff;
  for (const character of text) {
    crc ^= character.charCodeAt(0) << 8;
    for (let i = 0; i < 8; i++) crc = ((crc << 1) ^ (crc & 0x8000 ? 0x1021 : 0)) & 0xffff;
  }
  return crc.toString(36).padStart(4, "0");
}

/** MC2 retains its original byte format. MT1 omits the army field entirely. */
export function encodePlan(plan: SharedPlan): string {
  const strategy = STRATEGIES.indexOf(plan.strategy);
  if (strategy < 0) throw new Error("投放策略不支持");
  const t = plan.tactics;
  validateTactics(t, t.steps.map(s => ({ id: s.card, group: "", name: "", preview: "" })));
  const flags = Number(t.enabled) | (Number(t.prepareCamera) << 1);
  const steps = t.steps.map(s => [
    requireCode(s.card), ...[s.count, s.x, s.y, s.delayMs, s.intervalMs].map(n => n.toString(36)),
  ].join(".")).join(",");
  const fields = [String(strategy)];
  const army = plan.army;
  if (army?.entries.length) {
    validateArmy(army);
    fields.push(army.entries.map(e => requireCode(e.id) + "." + e.count.toString(36)).join(","));
  }
  fields.push(flags + ";" + steps);
  const body = fields.join(":");
  return (army?.entries.length ? ARMY : TACTICS) + body + ":" + checksum(body);
}

export function encodeArmy(plan: FullPlan): string {
  if (!plan.army.entries.length) throw new Error("请先配置卡组和策略");
  return encodePlan(plan);
}

function decodePlan(code: string, cards: ArmyCard[]): SharedPlan {
  const full = code.startsWith(ARMY);
  if ((!full && !code.startsWith(TACTICS)) || code.length > 8000) throw new Error("分享码格式或版本不支持");
  const fields = code.slice((full ? ARMY : TACTICS).length).split(":");
  const sum = fields.pop();
  if (fields.length !== (full ? 3 : 2) || !/^[0-3]$/.test(fields[0]) || checksum(fields.join(":")) !== sum) {
    throw new Error("分享码已损坏");
  }

  // Extra or newly introduced cards without a stable code must not break old imports.
  const ids = new Map<string, string | null>();
  for (const card of cards) {
    const key = cardCode(card.id);
    if (key) ids.set(key, ids.has(key) ? null : card.id);
  }
  function resolve(key: string) {
    const id = ids.get(key);
    if (!id) throw new Error("分享码包含未知卡牌或编号冲突");
    return id;
  }
  const [flags, rawSteps, extra] = fields[full ? 2 : 1].split(";");
  if (!/^[0-3]$/.test(flags) || rawSteps === undefined || extra !== undefined) throw new Error("战术格式无效");
  const steps = rawSteps ? rawSteps.split(",").map(token => {
    if (!/^[uesvq][0-9a-z]+(?:\.[0-9a-z]+){5}$/.test(token)) throw new Error("战术步骤格式无效");
    const [key, ...values] = token.split(".");
    const [count, x, y, delayMs, intervalMs] = values.map(n => parseInt(n, 36));
    return { card: resolve(key), count, x, y, delayMs, intervalMs };
  }) : [];
  const tactics = { enabled: !!(Number(flags) & 1), prepareCamera: !!(Number(flags) & 2), steps };
  validateTactics(tactics, cards);
  const plan: SharedPlan = { strategy: STRATEGIES[Number(fields[0])], tactics };
  if (full) {
    const entries = fields[1].split(",").map(token => {
      if (!/^[uesvq][0-9a-z]+\.[0-9a-z]+$/.test(token)) throw new Error("卡牌格式无效");
      const [key, amount] = token.split(".");
      return { id: resolve(key), count: parseInt(amount, 36) };
    });
    plan.army = { entries };
    validateArmy(plan.army);
  }
  return plan;
}

export function decodeArmy(code: string, cards: ArmyCard[]): FullPlan {
  const plan = decodePlan(code.trim(), cards);
  if (!plan.army) throw new Error("此分享码仅包含战术");
  return { ...plan, army: plan.army };
}

/** Only the settings encoded in the code are trusted on import. */
export function shareText(plan: SharedPlan, cards: ArmyCard[], name?: string): string {
  const code = encodePlan(plan);
  const label = (id: string, count: number) => {
    const card = cards.find(c => c.id === id);
    if (!card) throw new Error("方案包含未知卡牌");
    return cardName(card) + " ×" + count;
  };
  const title = name?.replace(/\s+/g, " ").trim().slice(0, 80).replace(/(M[CT]\d+):/gi, "$1：");
  const entries = plan.army?.entries;
  const lines = ["MaaCoC · " + (title || (entries?.length ? "配兵与战术" : "战术分享"))];
  lines.push(presetName(plan.strategy) + (entries?.length ? "" : " · 仅战术，保留当前配兵"));
  if (entries?.length) lines.push(entries.map(e => label(e.id, e.count)).join("、"));
  const { enabled, prepareCamera, steps } = plan.tactics;
  if (steps.length) {
    const order = steps.map(s => label(s.card, s.count)).join(" → ");
    lines.push((enabled ? (prepareCamera ? "调整镜头后投放" : "直接投放") : "未启用的自定义步骤") + " · " + order);
  }
  lines.push(code);
  return lines.join("\n");
}

/** Accept a single bare code, quoted message or forum post. Never merge multiple plans. */
export function parseShareText(text: string, cards: ArmyCard[]): SharedPlan {
  if (text.length > 16_384) throw new Error("分享文本过长，请仅粘贴一条分享码");
  const starts = Array.from(text.matchAll(/M[CT]\d+:/gi));
  if (!starts.length) throw new Error("没有找到支持的 MaaCoC 分享码");
  if (starts.length > 1) throw new Error("检测到多个分享码，请每次只导入一条");
  const index = starts[0].index!;
  const code = text.slice(index).match(/^[a-zA-Z0-9.,:;]+(?=$|[\s*\x60"'“”‘’()（）[\]【】<>，。！、])/);
  if (!code || (index > 0 && /[a-zA-Z0-9_]/.test(text[index - 1]))) throw new Error("分享码格式无效");
  return decodePlan(code[0], cards);
}
