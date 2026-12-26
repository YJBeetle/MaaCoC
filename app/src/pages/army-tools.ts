import type { ArmyCard, ArmyPlan } from "../api";

// Search aliases live only in the UI. Share codes and matching keep the original IDs.
const names: Record<string, string> = {
  Barbarian: "野蛮人", Archer: "弓箭手", Giant: "巨人", Goblin: "哥布林", Breaker: "炸弹人",
  Balloon: "气球兵", Wizard: "法师", Healer: "天使", Dragon: "飞龙", "P.E.K.K.A": "皮卡超人",
  BabyDragon: "飞龙宝宝", Miner: "掘地矿工", ElectroDragon: "雷电飞龙", Yeti: "大雪怪",
  DragonRider: "龙骑士", ElectroTitan: "雷霆泰坦", RootRider: "根蔓骑士", Thrower: "投掷者",
  MeteorGolem: "陨石戈仑", Minion: "亡灵", HogRider: "野猪骑士", Valkyrie: "瓦基丽武神",
  Golen: "戈仑石人", Witch: "女巫", LavaHound: "熔岩猎犬", Bowler: "巨石投手",
  IceGolem: "戈仑冰人", Headhunter: "英雄猎手", ApprenticeWarden: "学徒咏王", Druid: "德鲁伊",
  Furnace: "熔炉", RoyaleGhost: "皇家幽灵", BattleRam: "野蛮人攻城槌", IceWizard: "寒冰法师",
  Firecracker: "烟花炮手", RamRider: "蛮羊骑士", PartyWizard: "派对法师", FrostYeti: "冰霜雪怪",
  SneakyGoblin: "隐秘哥布林", SuperWallBreaker: "超级炸弹人", RocketBalloon: "火箭气球兵",
  InfernoDragon: "地狱飞龙", IceHound: "寒冰猎犬", "Barch Squad": "野蛮人弓箭手小队",
  BarchSquad: "野蛮人弓箭手小队", BabyDragonSquad: "飞龙宝宝小队", BalloonSquad: "气球兵小队",
  DragonSquad: "飞龙小队", GiantWizardSquad: "巨人法师小队", GolemWitchSquad: "戈仑石人女巫小队",
  HealerSquad: "天使小队", HogRiderSquad: "野猪骑士小队", MinerSquad: "掘地矿工小队",
  MinionSquad: "亡灵小队", PekkaTitanSquad: "皮卡泰坦小队", WallBreakerSquad: "炸弹人小队",
  SpellLightning: "雷电法术", SpellHealing: "治疗法术", SpellRage: "狂暴法术", SpellJump: "弹跳法术",
  SpellFreeze: "冰冻法术", SpellClone: "镜像法术", SpellInvisibility: "隐形法术", SpellRecall: "召回法术",
  SpellRevive: "复活法术", SpellPoison: "毒药法术", SpellEarthquake: "地震法术", SpellSpeed: "急速法术",
  SpellSkeleton: "骷髅法术", SpellBat: "蝙蝠法术", SpellTotem: "图腾法术", SpellOvergrowth: "蔓生法术",
  WallWrecker: "攻城战车", BattleBlimp: "攻城飞艇", StoneSlammer: "攻城气球", SiegeBarracks: "攻城训练营",
  LogLauncher: "攻城滚木车", FlameFlinger: "攻城烈焰车", BattleDrill: "攻城钻地机",
};

export function cardName(card: ArmyCard) {
  const base = card.name.startsWith("Super") && names[card.name.slice(5)];
  const name = names[card.name] ?? (base ? "超级" + base : card.name);
  return card.id === "Unit/110_MeteorGolem" ? name + " · 活动" : name;
}

export function matchesCard(card: ArmyCard, query: string) {
  const normalize = (text: string) => text.toLowerCase().replace(/[.\s_-]/g, "");
  return [cardName(card), card.name, card.id].some(name => normalize(name).includes(normalize(query)));
}

export function changedCards(local: ArmyPlan, phone: ArmyPlan) {
  const counts = new Map(phone.entries.map(e => [e.id, e.count]));
  for (const { id, count } of local.entries) {
    if (counts.get(id) === count) counts.delete(id);
    else if (!counts.has(id)) counts.set(id, 0);
  }
  return counts;
}

// Coordinates are relative to the full 16:9 image, including the two masked bands.
export function tacticPoint(u: number, v: number) {
  const x = Math.floor(u * 1280);
  const y = Math.floor(v * 720);
  return x >= 0 && x < 1280 && y >= 40 && y <= 560 ? { x, y } : null;
}
