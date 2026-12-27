import type { ArmyCard, Frame, Settings, TacticStep, Tactics } from "../api";
import { validateTactics } from "../tactics";
import { el } from "../dom";
import { cardName, tacticPoint } from "./army-tools";

import { BattlePreview, type BattleAnalysis } from "./battle-preview";
import "./battle-preview.css";

export class TacticsEditor {
  private readonly preview: BattlePreview;
  readonly element = el("div", { class: "tactics-editor" });
  private key = "";
  private settings!: Settings;
  private cards: ArmyCard[] = [];
  private busy = false;
  private saving = false;
  private error = el("p", { class: "army-error", role: "alert" });
  private current = 0;
  private image = "";
  private frame: Frame | null = null;

  constructor(private persist: (next: Partial<Settings>) => Promise<void>, analyze: (dataUrl: string) => Promise<BattleAnalysis>) {
    this.preview = new BattlePreview(analyze);
  }

  clearImage() {
    if (this.image) this.key = "";
    this.frame = null;
    this.image = "";
  }

  render(settings: Settings, cards: ArmyCard[], busy: boolean, frame: Frame | null) {
    this.settings = settings;
    this.cards = cards;
    this.busy = busy;
    this.preview.setBusy(busy);
    this.frame = frame;
    const plan = settings.tactics;
    const locked = busy || this.saving;
    this.current = Math.max(0, Math.min(this.current, plan.steps.length - 1));
    const key = JSON.stringify([plan, settings.strategy, settings.army, locked, cards.length, this.current, !!this.image, this.canFreeze()]);
    if (key === this.key) return;
    this.key = key;
    const toolbar = el("div", { class: "army-toolbar" });
    for (const [prop, label] of [["enabled", "启用自定义战术"], ["prepareCamera", "先缩小并向右拖动画面"]] as const) {
      const input = el("input", { type: "checkbox" });
      input.checked = plan[prop];
      input.disabled = locked || (prop === "enabled" && !plan.steps.length);
      input.onchange = () => void this.save({ ...plan, [prop]: input.checked });
      const field = el("label");
      field.append(input, document.createTextNode(label));
      toolbar.append(field);
    }
    const add = el("md-outlined-button", { text: "添加步骤" });
    add.toggleAttribute("disabled", locked || plan.steps.length >= 32 || !cards.length);
    add.onclick = () => {
      const step = { card: settings.army.entries[0]?.id || cards[0].id, count: 1, x: 150, y: 310, delayMs: 0, intervalMs: 150 };
      void this.save({ ...plan, steps: [...plan.steps, step] }, plan.steps.length);
    };
    toolbar.append(add);
    const workspace = el("div", { class: "tactic-workspace" });
    const side = el("div", { class: "tactic-steps" });
    const view = el("div");
    view.append(this.map(plan, locked));
    const freeze = el("button", { type: "button", text: this.image ? "返回坐标网格" : "使用当前画面" });
    freeze.disabled = !this.image && !this.canFreeze();
    freeze.onclick = () => {
      this.image = this.image ? "" : this.frame?.dataUrl ?? "";
      this.refresh();
    };
    const caption = el("div", { class: "tactic-caption" });
    caption.append(freeze, el("span", { text: this.image ? "定格预览 · 仅供定位" : "可定格 16:9 横屏预览" }));
    view.append(caption);
    const active = plan.steps[this.current];
    if (active) view.append(this.editor(plan, active, locked));
    view.append(this.error);
    side.append(el("h2", { text: `投放顺序 · ${plan.steps.length}/32` }));
    if (!active) side.append(el("p", { text: "先添加步骤，再选择卡牌和投放位置。" }));
    plan.steps.forEach((step, index) => {
      const card = cards.find(c => c.id === step.card);
      const item = el("button", { type: "button", class: "tactic-item", "aria-pressed": String(index === this.current) });
      item.append(el("span", { text: String(index + 1) }));
      if (card) item.append(el("img", { src: card.preview, alt: "" }));
      item.append(el("span", { text: card ? cardName(card) : step.card }), el("small", { text: "×" + step.count }));
      item.onclick = () => { this.current = index; this.refresh(); };
      side.append(item);
    });
    workspace.append(side, view);
    const help = el("p", { text: busy ? "流程运行中，停止后可编辑战术。" :
      "选择步骤后点击网格定位。按 1280 × 720 固定坐标投放，灰色区域不可选。不可用卡牌会跳过。" });
    if (settings.strategy === "smart-spread") {
      help.append(plan.enabled ? "自定义战术已启用，智能选边不生效。" : "启用自定义战术后将暂停智能选边。");
    } else if (!busy) help.append("剩余卡牌沿用通用策略。");
    this.element.replaceChildren(toolbar, help, this.preview.element, workspace);
    const selected = side.querySelector<HTMLElement>('[aria-pressed="true"]');
    if (selected) side.scrollTop = selected.offsetTop - side.clientHeight / 2;
  }

  private canFreeze() {
    return !!this.frame?.landscape && this.frame.width * 9 === this.frame.height * 16;
  }

  private map(plan: Tactics, locked: boolean) {
    const board = el("div", { class: "tactic-map", "aria-label": "投放坐标，亦可用下方 X 和 Y 输入框调整", role: "img" });
    if (this.image) board.append(el("img", { src: this.image, alt: "" }));
    else board.append(el("div", { class: "tactic-field" }));
    board.append(el("div", { class: "tactic-mask" }));
    plan.steps.forEach((step, i) => {
      const marker = el("span", { class: "tactic-marker", text: String(i + 1) });
      marker.classList.toggle("active", this.current === i);
      marker.style.left = (step.x + 0.5) / 12.8 + "%";
      marker.style.top = (step.y + 0.5) / 7.2 + "%";
      board.append(marker);
    });
    if (!locked && plan.steps.length) {
      board.classList.add("editable");
      board.onclick = event => {
        const box = board.getBoundingClientRect();
        const point = tacticPoint((event.clientX - box.left) / box.width, (event.clientY - box.top) / box.height);
        if (!point) { this.error.textContent = "请在 Y 为 40～560 的区域内选择投放点。"; return; }
        this.patch(plan, point);
      };
    }
    return board;
  }

  private editor(plan: Tactics, step: TacticStep, locked: boolean) {
    const row = el("div", { class: "tactic-step" });
    const index = this.current;
    const select = el("select", { "aria-label": `步骤 ${index + 1} 卡牌` });
    for (const card of this.cards) {
      select.append(el("option", { value: card.id, text: `${cardName(card)} · ${card.name}` }));
    }
    select.value = step.card;
    select.disabled = locked;
    select.onchange = () => this.patch(plan, { card: select.value });
    row.append(el("strong", { text: `第 ${index + 1} 步` }), select);
    for (const [text, delta] of [["↑", -1], ["↓", 1]] as const) {
      const move = el("button", { type: "button", text, "aria-label": delta < 0 ? "上移" : "下移" });
      const target = index + delta;
      move.disabled = locked || target < 0 || target >= plan.steps.length;
      move.onclick = () => {
        const steps = [...plan.steps];
        [steps[index], steps[target]] = [steps[target], steps[index]];
        void this.save({ ...plan, steps }, target);
      };
      row.append(move);
    }
    const remove = el("button", { type: "button", text: "删除" });
    remove.disabled = locked;
    remove.onclick = () => {
      const steps = plan.steps.filter((_, i) => i !== index);
      void this.save({ ...plan, steps, enabled: steps.length ? plan.enabled : false });
    };
    row.append(remove);
    const fields = el("div", { class: "tactic-fields" });
    for (const [field, label, min, max] of [["count", "点击次数", 1, 400], ["x", "X", 0, 1279], ["y", "Y", 40, 560], ["delayMs", "等待 ms", 0, 60000], ["intervalMs", "间隔 ms", 50, 5000]] as const) {
      const wrap = el("label", { text: label });
      const input = el("input", { type: "number", min: String(min), max: String(max), step: "1", value: String(step[field]) });
      input.disabled = locked;
      input.onchange = () => this.patch(plan, { [field]: input.valueAsNumber });
      wrap.append(input);
      fields.append(wrap);
    }
    row.append(fields);
    return row;
  }

  private patch(plan: Tactics, patch: Partial<TacticStep>) {
    void this.save({ ...plan, steps: plan.steps.map((step, i) => i === this.current ? { ...step, ...patch } : step) });
  }

  private refresh() {
    this.render(this.settings, this.cards, this.busy, this.frame);
  }

  private async save(plan: Tactics, index = this.current) {
    if (this.busy || this.saving) return;
    this.saving = true;
    try {
      validateTactics(plan, this.cards);
      await this.persist({ tactics: plan });
      this.current = index;
      this.error.textContent = "";
    } catch (err) { this.error.textContent = String(err); }
    finally { this.saving = false; this.key = ""; this.refresh(); }
  }
}
