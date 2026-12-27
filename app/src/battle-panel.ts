import type { NodeEvent, RecognizedCard, Settings, Status } from "./api";
import { cardName } from "./pages/army-tools.ts";
import { el } from "./dom.ts";
import { planLabel, presetName } from "./strategy.ts";

const stages: Record<string, string> = {
  SetScreen: "设置分辨率", AttackLoop: "识别游戏画面", Main: "启动", Launch: "启动", AttackStart: "寻找对手", FindMatch: "寻找对手",
  AttackStartAgain: "寻找对手", FindNext: "寻找对手", BattleReady: "准备投放",
  AirOpening: "准备气球探路", AirProbeBalloon: "选择探路气球", AirProbe: "分点投放探路气球",
  SpreadZoom: "缩小镜头", SpreadZoomAgain: "缩小镜头", SpreadPan: "移动镜头",
  SmartInspect: "等待镜头稳定", SmartConfirm: "确认进攻方向",
  SmartFallback: "回退到左侧分散", SmartReset: "重置选边状态",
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
    .replace(/^(?:Spread|Smart)(Unit|Spell)\d+$/, "Spread$1")
    .replace(/^Smart(Siege|Hero)$/, "Spread$1")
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
  return planLabel(settings.strategy, settings.tactics.enabled);
}

/** Only the decision on the stable battle frame controls where troops go. */
export function placementSummary(status: Status, settings: Settings) {
  const data = status.placement;
  if (!data || status.phase !== "running" || status.taskKind === "readArmy" || status.taskKind === "applyArmy"
    || settings.strategy !== "smart-spread" || settings.tactics.enabled) return null;
  const { side, warehouses, points, reason } = data;
  const heading = side ? `本场选边 · ${side === "left" ? "左" : "右"}侧进攻` : "本场回退 · 左侧分散投放";
  const counts = `识别到 ${warehouses} 座仓库` + (side ? ` · ${points.length} 个落点` : "");
  const coordinates = side ? points.map(([x, y]) => `(${x}, ${y})`).join("、") : "";
  return { heading, counts, reason, coordinates };
}

type CardReadings = Pick<Status, "recognizedCards" | "cardsReadAt" | "cardAdvice">;

export function adviceLabel(advice: Status["cardAdvice"]) {
  return advice ? "建议 · " + presetName(advice.strategy) : "";
}
const heroNames: Record<string, string> = {
  King: "野蛮人之王", Queen: "弓箭女皇", Prince: "亡灵王子", Warden: "大守护者", Mars: "飞盾战神", Duke: "飞龙公爵",
};

export function recognizedCardLabel(card: RecognizedCard) {
  const group = card.id.split("/")[0];
  const name = (group === "Hero" && heroNames[card.name])
    || cardName({ id: card.id, group, name: card.name, preview: card.icon }) || card.id;
  const count = card.count == null ? "" : `×${card.count}`;
  return { name, count, title: `${name}${count} · 匹配分数 ${card.score.toFixed(3)}` };
}

function cardItem(card: RecognizedCard) {
  const { name, count, title } = recognizedCardLabel(card);
  const item = el("li", { class: "battle-card", title });
  const icon = el("div", { class: "battle-icon" });
  const placeholder = el("span", { text: name.slice(0, 1), "aria-hidden": "true" });
  if (card.icon) {
    const image = el("img", { alt: "", src: card.icon });
    image.addEventListener("error", () => image.replaceWith(placeholder), { once: true });
    icon.append(image);
  } else {
    icon.append(placeholder);
  }
  if (count) icon.append(el("span", { class: "battle-count", text: count }));
  item.append(icon, el("span", { class: "battle-name", text: name }));
  return item;
}

/** Rendering depends only on recognition results, including when the device preview is off. */
export class BattlePanel {
  readonly element = el("div", { class: "card bordered battle-panel" });
  private readonly cards = el("ol", { class: "battle-cards", "aria-label": "最近识别的卡牌", tabindex: "0" });
  private readonly advice = el("span", { class: "battle-advice" });
  private readonly progress = el("span", { class: "battle-progress" });
  private readonly empty = el("div", { class: "battle-empty", text: "进入战斗后显示识别到的卡牌" });
  private previous: RecognizedCard[] = [];
  private readAt: number | null = null;

  constructor() {
    const heading = el("div", { class: "battle-heading" });
    heading.append(el("span", { text: "最近识别的卡牌" }), this.advice, this.progress);
    this.cards.hidden = true;
    this.element.append(heading, this.cards, this.empty);
  }

  render({ recognizedCards = [], cardsReadAt, cardAdvice }: CardReadings) {
    const readAt = recognizedCards.length ? cardsReadAt ?? null : null;
    if (readAt !== this.readAt) {
      this.advice.textContent = readAt == null ? "" : adviceLabel(cardAdvice);
      this.advice.title = cardAdvice ? cardAdvice.reason + "。仅供参考，不自动切换。" : "";
      this.progress.textContent = readAt == null ? "" : new Date(readAt).toLocaleTimeString("zh-CN", { hour12: false });
      this.readAt = readAt;
    }
    // Keep the scroll position and decoded icons while polling unchanged slots.
    for (let i = 0; i < recognizedCards.length; i++) {
      const card = recognizedCards[i];
      const previous = this.previous[i];
      if (!previous) {
        this.cards.append(cardItem(card));
      } else if (previous.id !== card.id || previous.count !== card.count || previous.name !== card.name || previous.icon !== card.icon) {
        this.cards.children[i].replaceWith(cardItem(card));
      } else if (previous.score !== card.score) {
        (this.cards.children[i] as HTMLElement).title = recognizedCardLabel(card).title;
      }
    }
    if (this.previous.length !== recognizedCards.length) {
      while (this.cards.children.length > recognizedCards.length) this.cards.lastElementChild!.remove();
      this.cards.hidden = !recognizedCards.length;
      this.empty.hidden = !!recognizedCards.length;
      if (!recognizedCards.length) this.cards.scrollLeft = 0;
    }
    this.previous = recognizedCards;
  }
}
