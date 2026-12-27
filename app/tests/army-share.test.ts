import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import type { ArmyCard } from "../src/api";
import { encodeArmy, decodeArmy, encodePlan, parseShareText, shareText } from "../src/army-share.ts";
const cards = [{id:"Unit/114_TotemThrower",group:"Unit",name:"TotemThrower",preview:""}];
const plan = {army:{entries:[{id:cards[0].id,count:5}]},strategy:"air-probe" as const,tactics:{enabled:false,prepareCamera:false,steps:[]}};
test("分享码只传递卡组和策略，导入前完整校验", () => {
  assert.deepEqual(decodeArmy(encodeArmy(plan),cards),plan);
  assert.throws(() => decodeArmy("MC1:anything",cards));
  assert.throws(() => decodeArmy("MC2:broken",cards));
  assert.throws(() => decodeArmy(encodeArmy({...plan,army:{entries:[...plan.army.entries,...plan.army.entries]}}),cards));
  assert.throws(() => decodeArmy(encodeArmy({...plan,army:{entries:[{id:cards[0].id,count:-1}]}}),cards));
  assert.throws(() => decodeArmy(encodeArmy(plan),[]));
});

test("分享编号与卡牌目录排序无关，校验码拒绝文本改动", () => {
  const code = encodeArmy(plan);
  assert.ok(code.length < 35);
  assert.deepEqual(decodeArmy(code,[...cards].reverse()), plan);
  assert.throws(() => decodeArmy(code.replace(".5", ".6"),cards));
});

test("分享完整定点战术并拒绝越界投放", () => {
  const tactics={enabled:true,prepareCamera:true,steps:[{card:cards[0].id,count:3,x:150,y:310,delayMs:1000,intervalMs:100}]};
  const full={...plan,tactics};
  const code=encodeArmy(full);
  assert.ok(code.length<65);
  assert.deepEqual(decodeArmy(code,cards),full);
  assert.throws(()=>decodeArmy(encodeArmy({...full,tactics:{...tactics,steps:[{...tactics.steps[0],y:650}]}}),cards));
});

test("小队保留战斗卡 ID，同时计入兵种栏", () => {
  const squad = { id: "Squad/BarchSquad", group: "Unit", name: "Barch Squad", preview: "" };
  const withSquad = { ...plan, army: { entries: [...plan.army.entries, { id: squad.id, count: 1 }] } };
  assert.deepEqual(decodeArmy(encodeArmy(withSquad), [...cards, squad]), withSquad);
});

const catalog: ArmyCard[] = JSON.parse(readFileSync(new URL("../../assets/army.json", import.meta.url), "utf8"));
const step = { card: cards[0].id, count: 3, x: 150, y: 310, delayMs: 1000, intervalMs: 100 };
const onlyTactics = { strategy: plan.strategy, tactics: { enabled: true, prepareCamera: true, steps: [step] } };

test("智能选边追加为 4，四种已有预设的 MC2 和 MT1 编号均不变", () => {
  for (const [strategy, full, bare] of [
    ["spells-first", "MC2:0:u36.5:0;:0i35", "MT1:0:0;:082o"],
    ["units-first", "MC2:1:u36.5:0;:0afo", "MT1:1:0;:0ims"],
    ["left-spread", "MC2:2:u36.5:0;:0qaj", "MT1:2:0;:130o"],
    ["air-probe", "MC2:3:u36.5:0;:1aam", "MT1:3:0;:0zek"],
    ["smart-spread", "MC2:4:u36.5:0;:1cpw", "MT1:4:0;:18nl"],
  ] as const) {
    const preset = { strategy, tactics: plan.tactics };
    const army = { ...preset, army: plan.army };
    assert.equal(encodeArmy(army), full);
    assert.equal(encodePlan(preset), bare);
    assert.deepEqual(decodeArmy(full, cards), army);
    assert.deepEqual(parseShareText(bare, []), preset);
  }
  // Correct checksums, but the strategy number or tactical flags are invalid.
  for (const code of ["MT1:5:0;:0td1", "MT1:04:0;:0oc3", "MT1:4:4;:0991"]) {
    assert.throws(() => parseShareText(code, cards));
  }
});

test("智能选边随分享文本导入，自定义步骤启用时标明选边未生效", () => {
  const smart = { ...plan, strategy: "smart-spread" as const };
  const text = shareText(smart, cards);
  assert.match(text, /智能选边（试验）/);
  assert.deepEqual(parseShareText(text, cards), smart);
  const custom = { ...smart, tactics: onlyTactics.tactics };
  const customText = shareText(custom, cards);
  assert.match(customText, /自定义战术.*智能选边（试验）未启用/);
  assert.deepEqual(parseShareText(customText, cards), custom);
});

test("旧版 MC2 码按原字节格式生成和解码", () => {
  const old = "MC2:3:u36.5:0;:1aam";
  const custom = "MC2:3:u36.5:3;u36.3.46.8m.rs.2s:0eez";
  const full = { ...onlyTactics, army: plan.army };
  assert.equal(encodeArmy(plan), old);
  assert.equal(encodePlan(full), custom);
  assert.deepEqual(parseShareText(old, catalog), plan);
  assert.deepEqual(parseShareText("**" + old + "**", catalog), plan);
  assert.deepEqual(parseShareText("来自群聊\n分享码：" + custom + "。", catalog), full);
});

test("逐张验证仓库配兵和定点卡牌，目录中其他未分配编号的卡牌不影响导入", () => {
  const unknown = { id: "Unit/Upcoming", group: "Unit", name: "Upcoming", preview: "" };
  const updated = [unknown, ...catalog.toReversed()];
  assert.ok(catalog.length);
  for (const { id } of catalog) {
    const armed = {
      ...onlyTactics,
      army: { entries: [{ id, count: 1 }] },
      tactics: { ...onlyTactics.tactics, steps: [{ ...step, card: id }] },
    };
    assert.deepEqual(parseShareText(shareText(armed, catalog), updated), armed, id);
  }
  assert.throws(() => encodePlan({ ...plan, army: { entries: [{ id: unknown.id, count: 1 }] } }), /分享编号/);
  assert.throws(() => parseShareText(encodeArmy(plan), [unknown]), /未知卡牌/);
  const collision = { ...unknown, id: "Unit/114_Upcoming" };
  assert.throws(() => parseShareText(encodeArmy(plan), [collision, ...cards]), /编号冲突/);
});

test("MT1 仅导入策略和自定义步骤，不清除本地卡组或其他设置", () => {
  const draft = { ...plan, preferredDevice: "local", autoStart: false };
  const code = encodePlan(onlyTactics);
  assert.equal(code, "MT1:3:3;u36.3.46.8m.rs.2s:0a55");
  assert.equal(encodePlan({ ...onlyTactics, army: { entries: [] } }), code);
  assert.throws(() => decodeArmy(code, cards));
  const text = shareText(onlyTactics, cards);
  assert.match(text, /仅战术/);
  const patch = parseShareText(text, cards);
  assert.deepEqual(patch, onlyTactics);
  assert.deepEqual({ ...draft, ...patch }, { ...draft, ...onlyTactics });
  const preset = { strategy: plan.strategy, tactics: plan.tactics };
  assert.deepEqual(parseShareText(shareText(preset, []), []), preset);
});

test("论坛贴包含中文卡名和策略，只采用分享码内的方案", () => {
  const draft = {
    ...plan, preferredDevice: "private-device", autoStart: true,
    army: { entries: [{ id: "Unit/13_ElectroDragon", count: 11 }, { id: "Unit/6_Balloon", count: 4 }] },
  };
  const post = shareText(draft, catalog, "雷龙开局\nMT1:同名标题");
  assert.match(post, /雷龙开局/);
  assert.match(post, /气球探路/);
  assert.match(post, /雷电飞龙 ×11、气球兵 ×4/);
  assert.doesNotMatch(post, /private-device|autoStart/);
  assert.ok(post.endsWith(encodeArmy(draft)));
  const quoted = post.replace("雷电飞龙 ×11", "女巫 ×100").split("\n").map(s => "> " + s).join("\r\n");
  assert.deepEqual(parseShareText(quoted, catalog), { ...plan, army: draft.army });
});

test("拒绝整段文本中的多码、错码和截断，拒绝数量越界", () => {
  const a = encodeArmy(plan);
  const b = encodePlan(onlyTactics);
  for (const text of [a + "\n" + a, a + " " + b, b + "\nMC1:broken"]) {
    assert.throws(() => parseShareText(text, cards), /多个/);
  }
  for (const text of ["", "MC9:" + a.slice(4), a + "_noise", a.slice(0, -1), b.replace(".3.", ".4."), b + "x",
    b.replace("MT1", "MC2"), " ".repeat(16384) + a]) {
    assert.throws(() => parseShareText(text, catalog), text);
  }
  const troops = catalog.filter(c => c.id.startsWith("Unit/"));
  const extraTroops = [...troops.slice(0, 6), catalog.find(c => c.id === "Squad/BarchSquad")!];
  assert.throws(() => encodePlan({ ...plan, army: { entries: extraTroops.map(({ id }) => ({ id, count: 1 })) } }));
  assert.throws(() => encodePlan({ ...onlyTactics, tactics: { ...onlyTactics.tactics, steps: [{ ...step, x: 1280 }] } }));
});

test("即使校验码正确也拒绝重复兵种、超量和非法战术参数", () => {
  for (const invalid of ["MC2:3:u36.5,u36.5:0;:0qgx", "MC2:3:u36.0:0;:0h0b", "MC2:3:u36.b5:0;:0b5b"]) {
    assert.throws(() => parseShareText(invalid, catalog), /数量/);
  }
  for (const invalid of ["MT1:3:3;u36.3.zk.8m.rs.2s:0eo1", "MT1:3:1;:0pal", "MT1:3:3;u36.3.46.8m.rs.2s,u36.3.46.8m.rs.0:0bmz"]) {
    assert.throws(() => parseShareText(invalid, catalog), /战术/);
  }
});
