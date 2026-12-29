import type { Strategy } from "./strategy";
export type { Strategy };

export interface ArmyCard { id: string; group: string; name: string; preview: string; }
export interface ArmyPlan { entries: { id: string; count: number }[]; }

export interface ClanChallenge {
  slot: number;
  title: string;
  description: string | null;
  points: number | null;
  active: boolean;
  progress: string | null;
  recommended: boolean;
  reason: string;
  /** Base64 PNG for manual captures. Automatic updates omit these images. */
  icon?: string | null;
}

export interface ClanGamesReport {
  readAt: number;
  remainingMinutes: number | null;
  personal: number | null;
  personalGoal: number | null;
  clan: number | null;
  clanGoal: number | null;
  tasks: ClanChallenge[];
  note: string;
}

export interface ClanGamesStatus {
  message: string;
  updatedAt: number;
  report: ClanGamesReport | null;
}

export interface LootFilter {
  adaptToStorage: boolean;
  enabled: boolean;
  minGold: number;
  minElixir: number;
  minDark: number;
  minGoldElixir: number;
  matchAny: boolean;
  maxSkips: number;
}

/** Contract between the UI and the engine.

The same interface is served by the Tauri shell in the app and by a mock in the
browser, so the UI can be driven and asserted without a device or a window. */

export interface NodeEvent {
  at: number;
  wall: number;
  recoId: number;
  kind: "recognition" | "action";
  node: string;
  focus: string;
  hit: boolean;
  boxRect: [number, number, number, number] | null;
  score: number;
  candidates: number;
  filtered: number;
  error: boolean;
}

export type Phase = "idle" | "connecting" | "ready" | "running" | "error";

export interface ResourceReading { current: number | null; capacity: number | null; readAt: number | null; currentFailed: boolean; capacityFailed: boolean; }

export interface BuildInfo { version: string; revision: string; builtAt: number }

export interface MetricsSnapshot {
  strategy?: Strategy | null;
  customTactics?: boolean;
  startedAtMs?: number;
  hourly?: { hourMs: number; net: (number | null)[] }[];
  lootAttempts?: number;
  lootReads?: number;
  active: boolean;
  elapsedMs: number;
  battles: number;
  averageSearchMs: number | null;
  averageBattleMs: number | null;
  skips: number;
  unreadableSkips: number;
  retries: number;
  failures: number;
  recoveries: number;
  reconnects: number;
  hits: number;
  misses: number;
  topMisses: [string, number][];
  resources: { observedMs?: number | null; net: number | null; perHour: number | null; etaMs: number | null }[];
}

export interface RecognizedCard {
  id: string;
  name: string;
  icon: string;
  score: number;
  x: number;
  count?: number | null;
}

export interface Status {
  clanGamesStatus: ClanGamesStatus | null;
  recognizedCards?: RecognizedCard[];
  cardAdvice?: { strategy: Strategy; reason: string } | null;
  cardsReadAt?: number | null;
  metrics?: MetricsSnapshot;
  taskKind?: "farming" | "readArmy" | "applyArmy" | null;
  /** A successful read is pending consumption, even if the screen reset failed. */
  armyReadComplete?: boolean;
  connectionFailures?: number;
  watchdogWarning?: string | null;
  phase: Phase;
  detail: string;
  taskError?: string;
  battles: number;
  uptimeMs: number;
  currentNode: string;
  /** Physical and current panel size, as `wm size` reports them. */
  panel: string;
  /** Actual deployment decision on the stable, zoomed frame, independent of loot filtering. */
  placement?: {
    side: "left" | "right" | null;
    reason: string;
    points: [number, number][];
    warehouses: number;
  } | null;
  latestLoot?: {
    room?: [number, number, number] | null;
    advice?: { side: "left" | "right" | null; reason: string } | null;
    amounts: [number, number, number] | null; decision: "retry" | "unreadable" | "attack" | "skip" | "skipLimit"; skips: number; maxSkips: number } | null;
  resources?: (ResourceReading | null)[];
}

export interface TacticStep { card: string; count: number; x: number; y: number; delayMs: number; intervalMs: number; }
export interface Tactics { enabled: boolean; prepareCamera: boolean; steps: TacticStep[]; }

export interface SavedPlan { name: string; strategy: Strategy; tactics: Tactics; army?: ArmyPlan; }

export interface Settings {
  savedPlans: SavedPlan[];
  army: ArmyPlan;
  strategy: Strategy;
  tactics: Tactics;
  stopWhenFull: boolean;
  lootFilter: LootFilter;
  entry: string;
  preferredDevice: string | null;
  autoStart: boolean;
  autoClanGames: boolean;
  frameIntervalMs: number;
  showMisses: boolean;
  overlayHits: boolean;
  recordFrames: boolean;
  themeMode: "system" | "light" | "dark";
}

export interface DeviceItem {
  label: string;
  address: string;
}

export interface Frame {
  receivedAt?: number;
  dataUrl: string;
  width: number;
  height: number;
  landscape: boolean;
}

/** Where the app keeps its own files — the address to ask for when reporting a bug. */
export interface Paths {
  logDir: string;
}

import type { EvidenceApi } from "./pages/evidence";

export interface EngineApi extends EvidenceApi {
  buildInfo(): Promise<BuildInfo>;
  history(): Promise<MetricsSnapshot[]>;
  readClanGames(): Promise<ClanGamesReport>;
  readonly mode: "tauri" | "mock";
  devices(): Promise<DeviceItem[]>;
  nodes(): Promise<string[]>;
  recognizedCards(readAt: number): Promise<RecognizedCard[]>;
  analyzeBattle(dataUrl: string): Promise<import("./pages/battle-preview").BattleAnalysis>;
  armyCards(): Promise<ArmyCard[]>;
  applyArmy(): Promise<Status>;
  readArmy(): Promise<Status>;
  readArmyResult(): Promise<Settings>;
  settings(): Promise<Settings>;
  saveSettings(next: Settings): Promise<Settings>;
  connect(): Promise<Status>;
  disconnect(): Promise<Status>;
  /** `wm size 1080x1920` on the device, or `wm size reset` when `reset`. The
     command re-reads the panel, so the new size arrives via the next status. */
  setScreenSize(reset: boolean): Promise<void>;
  start(): Promise<Status>;
  stop(): Promise<Status>;
  status(): Promise<Status>;
  paths(): Promise<Paths>;
  frame(): Promise<Frame | null>;
  events(): Promise<NodeEvent[]>;
}

export const DEFAULT_SETTINGS: Settings = {
  savedPlans: [],
  army: { entries: [] },
  strategy: "spells-first",
  tactics: { enabled: false, prepareCamera: false, steps: [] },
  stopWhenFull: true,
  lootFilter: { adaptToStorage: false, enabled: false, minGold: 0, minElixir: 0, minDark: 0, minGoldElixir: 1000000, matchAny: true, maxSkips: 30 },
  entry: "Main",
  preferredDevice: null,
  autoStart: false,
  autoClanGames: false,
  frameIntervalMs: 1000,
  showMisses: false,
  overlayHits: false,
  recordFrames: false,
  themeMode: "system",
};

export function formatUptime(ms: number): string {
  const total = Math.floor(ms / 1000);
  const minutes = Math.floor(total / 60)
    .toString()
    .padStart(2, "0");
  const seconds = (total % 60).toString().padStart(2, "0");
  return `${minutes}:${seconds}`;
}

/** Value shown in a timeline row: score plus how many candidates survived. */
export function eventValue(event: NodeEvent): string {
  if (event.kind === "action") return event.error ? "动作失败" : "";
  if (!event.candidates) return "";
  return `${event.score.toFixed(3)} · ${event.filtered}/${event.candidates}`;
}

export function eventLabel(event: NodeEvent): string {
  return event.focus || event.node;
}
