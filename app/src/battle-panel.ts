import type { Frame, NodeEvent, Settings, Status } from "./api";
import { el } from "./dom.ts";

const stages: Record<string, string> = {
  SetScreen: "设置分辨率", AttackLoop: "识别游戏画面", Main: "启动", Launch: "启动", AttackStart: "寻找对手", FindMatch: "寻找对手",
  AttackStartAgain: "寻找对手", FindNext: "寻找对手", BattleReady: "准备投放",
  AirOpening: "准备气球探路", AirProbeBalloon: "选择探路气球", AirProbe: "分点投放探路气球",
  SpreadZoom: "缩小镜头", SpreadZoomAgain: "缩小镜头", SpreadPan: "移动镜头",
  SpreadHeroWait: "等待英雄技能时机", SpreadHeroSkillReady: "确认战斗仍在进行",
  SpreadUnit: "分散投放兵种", SpreadSiege: "投放战车", SpreadHero: "投放英雄", SpreadSpell: "分散投放法术",
  SlideLeft: "准备投放", Deploy: "投放中", FindUnit: "投放兵种", DeployUnit: "投放兵种",
  FindSiege: "投放战车", DeploySiege: "投放战车", FindHero: "投放英雄", DeployHero: "投放英雄",
  SkillHero: "释放英雄技能", FindSpell: "投放法术", DeploySpell: "投放法术",
  WaitingEndLoop: "等待战斗结束", WaitingEnd: "战斗结束", ReturnHome: "返回村庄",
  WelcomeBack: "识别回村提示", WelcomeConfirm: "确认回村提示",
  RewardOkay: "领取奖励", StarBonusClaim: "领取胜利之星奖励", OpenBox: "领取奖励",
  Surrender: "结束战斗", SurrenderConfirmation: "结束战斗", TryReturnHome: "返回村庄",
  Exception: "恢复连接", OpenBoxTap: "领取奖励", CloseDialog: "关闭弹窗",
  OpenBoxFirstTap: "开启宝箱", OpenBoxRemaining: "继续开箱", OpenBoxSkip: "跳过宝箱动画", OpenBoxSkipConfirm: "确认领取宝箱",
  LootCheck: "筛选对手", LootRetry: "重读战利品", LootSkip: "跳过对手", LootReadFailed: "未读清战利品",
  LootSkipLimit: "已达跳过上限", StorageReadFailed: "仓库读取失败", StorageFullStop: "三项已满仓",
  BattleResultException: "恢复连接",
  ConnectionLostRetry: "重试游戏连接",
  ExceptionConfirmation: "恢复连接", OpenBoxContinue: "领取奖励",
  RequestFreeTroops: "请求免费援军", RequestFreeConfirm: "确认援军",
  BattleSpeedUp: "加速战斗", StorageContinue: "准备出击",
};

function nodeName(node: string): string {
  return node.replace(/!$/, "")
    .replace(/^DeploySpell\d+$/, "DeploySpell")
    .replace(/^SpreadUnit\d+$/, "SpreadUnit")
    .replace(/^SpreadSpell\d+$/, "SpreadSpell")
    .replace(/^AirProbe\d+$/, "AirProbe");
}

function stageFor(node: string): string | undefined {
  return stages[node] ?? (node.startsWith("Storage") ? "检查仓库" : node.startsWith("Loot") ? "筛选对手"
    : node.startsWith("Tactic") ? "执行自定义战术" : node.startsWith("Army") ? "配置军队" : undefined);
}

/** Recognition misses are normal branching, not a change of user-facing stage. */
export function runStage(status: Status, events: NodeEvent[]): string {
  if (status.phase !== "running") return { idle: "等待连接", connecting: "正在连接", ready: "准备就绪", error: "需要处理" }[status.phase];
  if (status.taskKind === "readArmy") return "读取手机卡组";
  if (status.taskKind === "applyArmy") return "应用卡组";
  return stageFor(currentNode(status, events)) ?? "运行中";
}

function currentNode(status: Status, events: NodeEvent[]) {
  for (let i = events.length - 1; i >= 0; i--) {
    const event = events[i];
    if (event.error || (!event.hit && event.kind !== "action")) continue;
    const node = nodeName(event.node);
    if (stageFor(node)) return node;
  }
  return nodeName(status.currentNode);
}

export function strategyLabel(settings: Settings): string {
  const preset = { "units-first": "兵种优先", "spells-first": "法术优先", "left-spread": "左侧分散投放", "air-probe": "气球探路" }[settings.strategy];
  return settings.tactics.enabled ? `自定义战术 · ${preset}` : preset;
}

/** Events identify the phase; the card bar itself stays a live image, including
 * counts and disabled cards. No guessed template names or second recognition. */
export class BattlePanel {
  readonly element = el("div", { class: "card bordered battle-panel" });
  readonly canvas = el("canvas", { "aria-label": "最近的战斗卡牌栏" }) as HTMLCanvasElement;
  private readonly title = el("span", { text: "卡牌栏" });
  private capturedAt: number | null = null;
  private readonly progress = el("span", { class: "battle-progress" });
  private readonly empty = el("div", { class: "battle-empty", text: "进入战斗后显示卡牌栏" });

  constructor() {
    const heading = el("div", { class: "battle-heading" });
    heading.append(this.title, this.progress);
    this.element.append(heading, this.canvas, this.empty);
  }

  clear() {
    this.capturedAt = null;
    this.canvas.hidden = true;
  }

  render(state: { frame: Frame | null; status: Status; settings: Settings; events: NodeEvent[] }, frameTime: number | null, draw: () => boolean) {
    const node = currentNode(state.status, state.events);
    const inBattle = node.startsWith("Tactic") || node.startsWith("Spread") || node.startsWith("Air") || [
      "BattleReady", "SlideLeft", "Deploy", "FindUnit", "DeployUnit", "FindSiege", "DeploySiege",
      "FindHero", "DeployHero", "SkillHero", "FindSpell", "DeploySpell", "WaitingEndLoop", "BattleSpeedUp",
    ].includes(node);
    const active = state.status.phase === "running" && !state.status.connectionFailures && inBattle;
    // The card strip belongs to a decoded picture, not the 250 ms UI clock.
    // Only redraw when the picture really changes.
    if (active && frameTime && frameTime !== this.capturedAt && draw()) {
      this.capturedAt = frameTime;
      this.progress.textContent = new Date(frameTime).toLocaleTimeString("zh-CN", { hour12: false });
    }
    this.title.textContent = !this.capturedAt || (active && this.capturedAt === frameTime) ? "卡牌栏" : "最近卡牌画面";
    this.progress.hidden = !this.capturedAt;
    this.canvas.hidden = !this.capturedAt;
    this.empty.hidden = !!this.capturedAt;
    this.empty.textContent = !state.settings.frameIntervalMs ? "画面刷新已关闭"
      : state.frame && !state.frame.landscape ? "设备处于竖屏" : "进入战斗后显示卡牌栏";
  }
}
