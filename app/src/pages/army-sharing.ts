import type { ArmyCard, Settings, TacticStep } from "../api";
import { parseShareText, shareText, type SharedPlan } from "../army-share.ts";
import { planLabel, presetHints } from "../strategy.ts";
import { el } from "../dom.ts";
import { cardName } from "./army-tools.ts";

// Order matters in the army editor. Keep incoming entries in their original
// order, then show any cards that would disappear from the local draft.
export function comparePlans(current: Settings, next: SharedPlan) {
  const before = new Map(current.army.entries.map(e => [e.id, e.count]));
  const after = new Map((next.army ?? current.army).entries.map(e => [e.id, e.count]));
  const ids = new Set([...after.keys(), ...before.keys()]);
  const cards = Array.from(ids, id => ({ id, before: before.get(id) ?? 0, after: after.get(id) ?? 0 }));
  const missing = [...new Set(next.tactics.steps.map(s => s.card))].filter(id => !after.has(id));
  const duration = next.tactics.steps.reduce((ms, s) => ms + s.delayMs + s.intervalMs * s.count, 0);
  return { cards: next.army ? cards : [], missing, duration };
}

function stepText(step: TacticStep, name: string) {
  return `${name} ×${step.count} · (${step.x}, ${step.y}) · 等待 ${step.delayMs} ms · 间隔 ${step.intervalMs} ms`;
}

function comparison(current: Settings, next: SharedPlan, cards: ArmyCard[]) {
  const lookup = new Map(cards.map(card => [card.id, card]));
  function name(id: string) {
    const card = lookup.get(id);
    return card ? cardName(card) : id;
  }
  const diff = comparePlans(current, next);
  const body = el("div", { class: "share-diff" });
  const change = (from: string, to: string) => from === to ? to : from + " → " + to;
  const mode = (plan: SharedPlan) => planLabel(plan.strategy, plan.tactics.enabled);
  const camera = (plan: SharedPlan) => plan.tactics.prepareCamera ? "先调整镜头" : "使用当前镜头";
  const heading = el("h2", { text: "导入预览" });
  heading.append(el("span", { class: "muted", text: "本地 → 导入" }));
  body.append(heading, el("p", { text: "投放策略 · " + change(mode(current), mode(next)) }));
  if (next.strategy === "smart-spread") {
    body.append(el("p", { class: "muted", text: next.tactics.enabled
      ? "自定义步骤按固定坐标执行。关闭自定义战术后才会自动选边。"
      : presetHints[next.strategy] + "。" }));
  }
  if (next.army) {
    const count = diff.cards.filter(c => c.before !== c.after).length;
    body.append(el("p", { class: "muted", text: `卡组 · ${next.army.entries.length} 种，${count} 种数量有变化` }));
    const list = el("ul", { class: "share-cards", "aria-label": "本地与导入的卡牌数量" });
    for (const { id, before, after } of diff.cards) {
      const row = el("li");
      const card = lookup.get(id);
      if (card?.preview) row.append(el("img", { src: card.preview, alt: "" }));
      row.append(el("span", { text: name(id) }), el("span", { class: before === after ? "" : "share-change", text: change(String(before), String(after)) }));
      list.append(row);
    }
    body.append(list);
  } else {
    body.append(el("p", { class: "muted", text: "仅导入战术，保留本地卡组。" }));
  }
  const { enabled, steps } = next.tactics;
  if (steps.length || current.tactics.steps.length) {
    const count = change(String(current.tactics.steps.length), String(steps.length));
    const state = enabled ? "已启用 · " + (current.tactics.enabled ? change(camera(current), camera(next)) : camera(next)) : "未启用";
    body.append(el("p", { text: `自定义步骤 · ${count} 步 · ${state}` }));
    const list = el("ol", { class: "share-steps" });
    steps.forEach((step, index) => {
      const item = el("li");
      const local = current.tactics.steps[index];
      const incoming = stepText(step, name(step.card));
      const previous = local && stepText(local, name(local.card));
      if (previous && previous !== incoming) item.append(el("del", { text: previous }));
      item.append(el("span", { text: incoming }));
      list.append(item);
    });
    if (steps.length) body.append(list);
    if (current.tactics.steps.length > steps.length) body.append(el("p", { class: "army-error", text: `将移除原方案末尾的 ${current.tactics.steps.length - steps.length} 个步骤。` }));
    if (diff.missing.length) body.append(el("p", { class: "army-error", text: "载入后的本地卡组缺少" + diff.missing.map(name).join("、") + "，实战中找不到的卡牌会跳过。" }));
    if (enabled && diff.duration >= 180000) body.append(el("p", { class: "army-error", text: "步骤等待与点击间隔合计达到 3 分钟，战斗结束前可能无法执行完。" }));
  }
  return body;
}

export class ArmySharing {
  readonly element = el("section", { class: "army-sharing card" });
  private readonly include = el("input", { type: "checkbox" });
  private withArmy = true;
  private readonly output = el("textarea", { readonly: "", rows: "5", spellcheck: "false", "aria-label": "待分享文本" });
  private readonly copyText = el("md-filled-button", { text: "复制分享文本" });
  private readonly copyCode = el("md-outlined-button", { text: "只复制分享码" });
  private readonly copyNote = el("p", { class: "army-hint", role: "status" });
  private readonly input = el("textarea", { rows: "5", spellcheck: "false", "aria-label": "要导入的分享文本", placeholder: "粘贴群聊、论坛中的整段文本，或 MC2 / MT1 分享码" });
  private readonly preview = el("md-outlined-button", { text: "预览差异" });
  private readonly note = el("p", { class: "army-hint", role: "status" });
  private readonly review = el("section", { class: "share-review", hidden: "", tabindex: "-1", "aria-label": "导入预览" });
  private readonly confirm = el("md-filled-button", { text: "确认载入本地" });
  private readonly warning = el("p", { class: "army-hint" });
  private settings!: Settings;
  private cards: ArmyCard[] = [];
  private key = "";
  private busy = false;
  private loading = false;
  private candidate?: { text: string; plan: SharedPlan };
  private post = "";
  private code = "";

  constructor(load: (next: SharedPlan) => Promise<void>) {
    const share = el("section");
    const options = el("label");
    options.append(this.include, "附带本地卡组");
    const buttons = el("div", { class: "army-toolbar" });
    buttons.append(this.copyText, this.copyCode);
    share.append(el("h2", { text: "分享当前方案" }), options, this.output, buttons, this.copyNote);
    this.include.onchange = () => {
      this.withArmy = this.include.checked;
      this.prepare();
    };
    this.copyText.onclick = () => void this.copy(this.post);
    this.copyCode.onclick = () => void this.copy(this.code);

    const receive = el("section");
    const actions = el("div", { class: "army-toolbar" });
    const clear = el("md-text-button", { text: "清空" });
    actions.append(this.preview, clear);
    receive.append(el("h2", { text: "导入他人方案" }), el("p", { class: "muted", text: "先核对分享码中的内容，确认后才会改动本地方案。" }),
      this.input, actions, this.note);
    this.input.oninput = () => this.resetPreview();
    clear.onclick = () => {
      if (this.loading) return;
      this.input.value = "";
      this.resetPreview();
      this.input.focus();
    };
    this.preview.onclick = () => {
      if (this.loading) return;
      this.resetPreview();
      try {
        const text = this.input.value;
        const plan = parseShareText(text, this.cards);
        const footer = el("div", { class: "army-toolbar" });
        footer.append(this.warning, this.confirm);
        this.review.replaceChildren(comparison(this.settings, plan, this.cards), footer);
        this.candidate = { text, plan };
        this.review.hidden = false;
        this.updateControls();
        this.review.focus({ preventScroll: true });
        this.review.scrollIntoView({ block: "start" });
      } catch (err) {
        this.note.textContent = err instanceof Error ? err.message : String(err);
      }
    };
    this.confirm.onclick = async () => {
      if (this.busy || this.loading || !this.candidate) return;
      if (this.candidate.text !== this.input.value) return this.resetPreview();
      this.loading = true;
      this.updateControls();
      try {
        await load(this.candidate.plan);
        this.resetPreview("已载入本地，可到「方案」另存。手机卡组未改动。");
      } catch (err) {
        this.note.textContent = err instanceof Error ? err.message : String(err);
        this.note.scrollIntoView({ block: "nearest" });
      } finally {
        this.loading = false;
        this.updateControls();
      }
    };
    const columns = el("div", { class: "share-columns" });
    columns.append(share, receive);
    this.element.append(columns, this.review);
  }

  render(settings: Settings, cards: ArmyCard[], busy: boolean) {
    if (this.settings === settings && this.cards === cards && this.busy === busy) return;
    this.busy = busy;
    const key = JSON.stringify([settings.army, settings.strategy, settings.tactics]);
    this.settings = settings;
    if (this.key !== key || this.cards !== cards) {
      this.cards = cards;
      this.key = key;
      this.prepare();
      this.resetPreview(this.candidate ? "本地方案已变更，请重新预览。" : "");
    }
    this.updateControls();
  }

  private prepare() {
    const { army, strategy, tactics } = this.settings;
    this.include.disabled = !army.entries.length;
    this.include.checked = this.withArmy && !this.include.disabled;
    const plan: SharedPlan = { strategy, tactics };
    if (this.include.checked) plan.army = army;
    this.post = this.code = "";
    try {
      this.post = shareText(plan, this.cards);
      this.code = this.post.slice(this.post.lastIndexOf("\n") + 1);
      this.copyNote.textContent = plan.army ? "可直接粘贴到群聊或论坛。" : "只分享投放策略和自定义战术。";
    } catch (err) {
      this.copyNote.textContent = err instanceof Error ? err.message : String(err);
    }
    this.output.value = this.post;
    this.copyText.toggleAttribute("disabled", !this.post);
    this.copyCode.toggleAttribute("disabled", !this.code);
  }

  private async copy(value: string) {
    if (!value) return;
    const post = this.post;
    try {
      await navigator.clipboard.writeText(value);
      if (this.post === post) this.copyNote.textContent = "已复制，可直接粘贴。";
    } catch {
      if (this.post !== post) return;
      this.output.focus();
      this.output.setSelectionRange(post.length - value.length, post.length);
      this.copyNote.textContent = "剪贴板不可用，已选中文本，请手动复制。";
    }
  }

  private resetPreview(message = "") {
    this.candidate = undefined;
    this.review.hidden = true;
    this.review.replaceChildren();
    this.note.textContent = message;
    this.updateControls();
  }

  private updateControls() {
    this.input.readOnly = this.loading;
    this.preview.toggleAttribute("disabled", this.loading || !this.input.value.trim() || !this.cards.length);
    this.confirm.toggleAttribute("disabled", this.loading || this.busy || !this.candidate);
    this.warning.textContent = this.busy ? "任务结束后才能载入。" : this.candidate?.plan.army
      ? "将替换本地卡组、策略及战术。不会操作手机。"
      : "将替换本地策略及战术，保留卡组。不会操作手机。";
  }
}
