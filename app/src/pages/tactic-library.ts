import type { ArmyCard, SavedPlan, Settings, Strategy, Tactics } from "../api";
import { presetName } from "../army-share.ts";
import { el } from "../dom.ts";
import { cardName } from "./army-tools.ts";

const LIMIT = 32;
const presets: Record<Strategy, string> = {
  "spells-first": "先施法，再从左侧集中出兵",
  "units-first": "从左侧集中出兵，最后施法",
  "left-spread": "兵种分三路，战车和英雄从中路跟进",
  "air-probe": "气球在左侧探路，主力随后分散投放",
};

type Draft = Pick<Settings, "strategy" | "tactics" | "army">;

export function planName(value: string, saved: SavedPlan[], previous?: string) {
  const name = value.trim();
  if (!name || [...name].length > 32 || /\p{Cc}/u.test(value)) throw new Error("名称须为 1～32 个字符，不能包含控制字符。");
  if (name !== previous && saved.some(plan => plan.name === name)) throw new Error("已有同名方案，请换一个名称。");
  return name;
}

export function addPlan(draft: Draft, saved: SavedPlan[], value: string, includeArmy: boolean): SavedPlan[] {
  if (saved.length >= LIMIT) throw new Error("最多保存 32 份方案，请先删除不用的方案。");
  if (includeArmy && !draft.army.entries.length) throw new Error("本地卡组为空，请先选卡。");
  const name = planName(value, saved);
  const { strategy, tactics, army } = draft;
  return [structuredClone({ name, strategy, tactics, ...(includeArmy ? { army } : {}) }), ...saved];
}

export function loadPlan({ strategy, tactics, army }: SavedPlan) {
  return structuredClone({ strategy, tactics, ...(army ? { army } : {}) });
}

export function usePreset(strategy: Strategy, tactics: Tactics) {
  return { strategy, tactics: { ...tactics, enabled: false } };
}

export function matchesDraft(plan: SavedPlan, draft: Draft) {
  const { tactics, army } = plan;
  return plan.strategy === draft.strategy && tactics.enabled === draft.tactics.enabled
    && tactics.prepareCamera === draft.tactics.prepareCamera && tactics.steps.length === draft.tactics.steps.length
    && tactics.steps.every((step, i) => {
      const other = draft.tactics.steps[i];
      return step.card === other.card && step.count === other.count && step.x === other.x && step.y === other.y
        && step.delayMs === other.delayMs && step.intervalMs === other.intervalMs;
    })
    && (!army || (army.entries.length === draft.army.entries.length
      && army.entries.every((e, i) => e.id === draft.army.entries[i].id && e.count === draft.army.entries[i].count)));
}

function button(text: string, click: () => void, cls = "") {
  const control = el("button", { type: "button", text, class: cls });
  control.onclick = click;
  return control;
}

function describe(plan: Draft | SavedPlan) {
  const { strategy, tactics } = plan;
  return (tactics.enabled ? `自定义 ${tactics.steps.length} 步 · ` : "") + presetName(strategy);
}

/** The library can only patch local settings. Phone operations stay in the army editor. */
export class TacticLibrary {
  readonly element = el("section", { class: "tactic-library" });
  private presets = el("fieldset", { class: "plan-presets", "aria-label": "内置预设" });
  private current = el("strong");
  private form = el("fieldset", { class: "plan-save", "aria-label": "保存当前草稿" });
  private name = el("input", { type: "text", "aria-label": "新方案名称", placeholder: "方案名称，最多 32 字符" });
  private withArmy = el("input", { type: "checkbox" });
  private message = el("div", { role: "status", class: "army-hint" });
  private total = el("span", { class: "muted" });
  private list = el("div", { class: "plan-list", role: "group", "aria-label": "我的方案" });
  private details = el("section", { class: "plan-details", "aria-label": "方案详情" });
  private actions = el("fieldset", { class: "plan-actions", "aria-label": "方案操作" });
  private settings!: Settings;
  private cards: ArmyCard[] = [];
  private selected = "";
  private busy = false;
  private writing = false;

  private readonly save: (patch: Partial<Settings>) => Promise<void>;

  constructor(save: (patch: Partial<Settings>) => Promise<void>) {
    this.save = save;
    const bar = el("div", { class: "plan-heading" });
    bar.append(el("h2", { text: "内置预设" }), this.current);
    for (const key of Object.keys(presets) as Strategy[]) {
      const title = presetName(key);
      const pick = button(title, () => void this.write(() => usePreset(key, this.settings.tactics), `已选用${title}，原有自定义步骤已保留。`));
      pick.append(el("small", { text: presets[key] }));
      pick.dataset.strategy = key;
      this.presets.append(pick);
    }
    const box = el("label");
    box.append(this.withArmy, "包含本地卡组");
    const saveForm = el("form");
    saveForm.onsubmit = event => {
      event.preventDefault();
      void this.write(() => ({
        savedPlans: addPlan(this.settings, this.settings.savedPlans, this.name.value, this.withArmy.checked),
      }), "当前草稿已另存为方案。", () => {
        this.selected = this.name.value.trim();
        this.name.value = "";
        this.list.scrollTop = 0;
      });
    };
    this.form.append(this.name, box, el("button", { type: "submit", text: "另存为方案", class: "primary" }));
    saveForm.append(this.form);
    const personal = el("div", { class: "plan-heading" });
    personal.append(el("h2", { text: "我的方案" }), this.total);
    const workspace = el("div", { class: "plan-workspace card" });
    workspace.append(this.list, this.details);
    this.element.append(bar, this.presets, personal, saveForm, this.message, workspace);
  }

  render(settings: Settings, cards: ArmyCard[], busy: boolean) {
    const changed = this.settings !== settings || this.cards !== cards;
    this.settings = settings;
    this.cards = cards;
    this.busy = busy;
    this.lock();
    if (changed) {
      this.notify("");
      this.refresh();
    }
  }

  private lock() {
    this.presets.disabled = this.form.disabled = this.actions.disabled = this.busy || this.writing;
  }

  private notify(text: string, error = false) {
    this.message.className = error ? "army-error" : "army-hint";
    this.message.textContent = text;
  }

  private async write(patch: () => Partial<Settings>, message: string, after?: () => void) {
    if (this.busy || this.writing) return;
    this.writing = true;
    this.lock();
    try {
      await this.save(patch());
      after?.();
      this.refresh();
      this.notify(message);
    } catch (error) {
      this.notify(error instanceof Error ? error.message : String(error), true);
    } finally {
      this.writing = false;
      this.lock();
    }
  }

  private refresh() {
    const { savedPlans, tactics, strategy, army } = this.settings;
    this.current.textContent = "当前 · " + describe(this.settings);
    this.presets.querySelectorAll("button").forEach(pick => {
      const active = !tactics.enabled && pick.dataset.strategy === strategy;
      pick.setAttribute("aria-pressed", String(active));
      pick.disabled = active;
    });
    this.withArmy.disabled = !army.entries.length;
    if (this.withArmy.disabled) this.withArmy.checked = false;
    this.total.textContent = `${savedPlans.length} / ${LIMIT}`;
    const selected = savedPlans.find(p => p.name === this.selected) ?? savedPlans[0];
    this.list.hidden = !selected;
    if (!selected) {
      this.selected = "";
      this.details.replaceChildren(el("p", { class: "muted", text: "选用上方预设或在「战术」里编排步骤，输入名称即可保存。载入方案只会更新本地草稿。" }));
      return;
    }
    this.list.replaceChildren(...savedPlans.map(plan => {
      const row = button(plan.name, () => { this.notify(""); this.show(plan); });
      row.append(el("small", { text: describe(plan) + (matchesDraft(plan, this.settings) ? " · 与草稿一致" : "") }));
      return row;
    }));
    this.show(selected);
  }

  private show(plan: SavedPlan) {
    this.selected = plan.name;
    Array.from(this.list.children).forEach((row, i) => {
      row.setAttribute("aria-pressed", String(this.settings.savedPlans[i].name === this.selected));
    });
    const { name, army, tactics } = plan;
    const title = el("h3", { text: name });
    this.details.replaceChildren(title, el("span", { class: "muted", text: describe(plan) }), this.actions);
    this.options(plan);
    const label = (id: string) => {
      const card = this.cards.find(c => c.id === id);
      return card ? cardName(card) : id;
    };
    const roster = army ? army.entries.map(e => `${label(e.id)} ×${e.count}`).join("、") : "仅保存战术，载入时保留当前卡组";
    this.details.append(el("p", { text: roster }));
    if (tactics.steps.length) {
      const camera = tactics.prepareCamera ? "先缩小并向右拖动" : "保持原镜头";
      const steps = el("ol");
      for (const s of tactics.steps) {
        steps.append(el("li", { text: `${label(s.card)} ×${s.count} · (${s.x}, ${s.y}) · 等待 ${s.delayMs} ms · 间隔 ${s.intervalMs} ms` }));
      }
      this.details.append(el("strong", { text: `自定义步骤${tactics.enabled ? "" : "（未启用）"} · ${camera}` }), steps);
    }
    this.details.scrollTop = 0;
  }

  private options(plan: SavedPlan) {
    const { name, army } = plan;
    const cancel = button("取消", () => { this.notify(""); this.options(plan); });
    const confirm = (prompt: string, label: string, apply: () => void) => {
      this.actions.replaceChildren(el("span", { text: prompt }), button(label, apply, "primary"), cancel);
      cancel.focus();
    };
    const load = button("载入草稿", () => {
      confirm(army ? "将覆盖本地卡组和战术，手机不变。" : "将覆盖本地战术，保留卡组。", "确认载入",
        () => void this.write(() => loadPlan(plan), "已载入本地草稿，可前往「分享」复制方案。"));
    }, "primary");
    load.disabled = matchesDraft(plan, this.settings);
    const rename = button("重命名", () => {
      const input = el("input", { type: "text", value: name, "aria-label": "修改方案名称" });
      const submit = () => void this.write(() => {
        const saved = this.settings.savedPlans;
        const next = planName(input.value, saved, name);
        return { savedPlans: saved.map(p => p.name === name ? { ...p, name: next } : p) };
      }, "已重命名。", () => { this.selected = input.value.trim(); });
      input.onkeydown = event => {
        if (event.isComposing) return;
        if (event.key === "Enter") submit();
        if (event.key === "Escape") cancel.click();
      };
      this.actions.replaceChildren(input, button("保存名称", submit, "primary"), cancel);
      input.select();
    });
    const remove = button("删除", () => {
      confirm(`确认删除「${name}」？当前草稿会保留。`, "确认删除",
        () => void this.write(() => ({ savedPlans: this.settings.savedPlans.filter(p => p.name !== name) }), "已删除方案。"));
    }, "remove");
    this.actions.replaceChildren(load, rename, remove);
  }
}
