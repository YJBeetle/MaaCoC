import type { DeviceItem, Settings, Strategy, LootFilter, Status, Paths } from "../api";
import { DEFAULT_SETTINGS } from "../api";
import { presetHints, presetName, STRATEGIES } from "../strategy";
import { el } from "../dom";
import { type ThemeMode } from "../theme";
import type { SettingsPatch } from "../session";
import { version as appVersion } from "../../package.json";
import { EvidenceViewer, type EvidenceApi } from "./evidence";
import "./settings-page.css";

interface SettingsActions extends EvidenceApi {
  refreshDevices(): Promise<void>;
  changeScreenSize(reset: boolean): Promise<void>;
}

interface SettingsPageState {
  status: Status;
  paths: Paths;
  buildInfo: { version: string; revision: string; builtAt: number } | null;
  sizeBusy: boolean;
  readingClans: boolean;
  linking: boolean;
  runAction: "starting" | "stopping" | null;
  settings: Settings;
  devices: DeviceItem[];
  nodes: string[];
  mode: "tauri" | "mock";
  running: boolean;
}

interface Option {
  value: string;
  label: string;
}

/** The MWC custom elements we touch, narrowed to the properties used here. */
interface Select extends HTMLElement {
  value: string;
  disabled: boolean;
}
interface Switch extends HTMLElement {
  selected: boolean;
}

const asOptions = (values: string[]): Option[] => values.map((value) => ({ value, label: value }));

const REFRESH_RATES: Option[] = [
  { value: "500", label: "0.5 秒" },
  { value: "1000", label: "1 秒" },
  { value: "2000", label: "2 秒" },
  { value: "0", label: "关闭" },
];

const THEME_MODES: Option[] = [
  { value: "system", label: "跟随系统" },
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
];

const STRATEGY_OPTIONS = STRATEGIES.map(value => ({ value, label: presetName(value) }));

const groups = [
  ["device", "设备", "devices", "设备连接", ["device", "autostart", "size"]],
  ["farm", "挂机", "play_circle", "仓库与收益筛选", [
    "full-stop", "loot-enabled", "loot-adapt", "loot-mode", "loot-gold", "loot-elixir", "loot-dark", "loot-total", "loot-skips",
  ]],
  ["strategy", "战斗", "swords", "战斗策略", ["strategy", "tactics"]],
  ["look", "界面", "palette", "界面与预览", ["theme", "interval"]],
  ["advanced", "高级与诊断", "troubleshoot", "高级与诊断", ["version", "entry", "misses", "overlay", "record", "log", "reset"]],
] as const;

function buildSettingsPage(): HTMLElement {
  const wrap = el("div", { class: "settings-page" });
  const tabs = el("div", { role: "tablist", "aria-label": "设置分类", "aria-orientation": "vertical" });
  const buttons: HTMLButtonElement[] = [];
  const panels: HTMLElement[] = [];
  const selectTab = (index: number) => {
    buttons.forEach((button, i) => {
      button.setAttribute("aria-selected", String(i === index));
      button.tabIndex = i === index ? 0 : -1;
      panels[i].hidden = i !== index;
    });
    if (wrap.parentElement) wrap.parentElement.scrollTop = 0;
  };

  wrap.append(tabs);
  groups.forEach(([id, label, icon, title, fields], index) => {
    const button = el("button", {
      type: "button", role: "tab", id: `settings-${id}`, "aria-controls": `card-${id}`,
    });
    button.append(el("md-icon", { text: icon, "aria-hidden": "true" }), label);
    button.addEventListener("click", () => selectTab(index));
    button.addEventListener("keydown", (e) => {
      const n = groups.length;
      const next = { ArrowDown: (index + 1) % n, ArrowUp: (index + n - 1) % n, Home: 0, End: n - 1 }[e.key];
      if (next === undefined) return;
      e.preventDefault();
      selectTab(next);
      buttons[next].focus();
    });
    buttons.push(button);
    tabs.append(button);
    const panel = el("section", {
      class: "card bordered", role: "tabpanel", id: `card-${id}`, "aria-labelledby": button.id,
    });
    const header = el("header");
    header.append(el("h2", { text: title }));
    panel.append(header);
    for (const field of fields) panel.append(el("div", { class: "field", id: `f-${field}` }));
    panels.push(panel);
    wrap.append(panel);
  });
  selectTab(0);
  return wrap;
}

export class SettingsPage {
  readonly element = buildSettingsPage();

  private updateLoot = (patch: Partial<LootFilter>) => {
    void this.persist({ lootFilter: patch });
  };

  private refreshing = false;
  private readonly refresh = el("md-text-button", { text: "刷新设备" });
  private readonly refreshError = el("div", { class: "settings-error", role: "alert" });
  private readonly setSize = el("md-outlined-button", { text: "设为 1080×1920" });
  private readonly resetSize = el("md-text-button", { text: "恢复默认" });
  private readonly reset = el("md-text-button", { text: "重置" });
  private readonly version = el("dd");
  private readonly revision = el("dd");
  private readonly builtAt = el("dd");
  private buildKey = "";

  constructor(private persist: (next: SettingsPatch) => Promise<void>, actions: SettingsActions) {
    this.element.querySelector("#card-device header")!.append(this.refresh);
    this.element.querySelector("#f-device")!.after(this.refreshError);
    this.refresh.addEventListener("click", async () => {
      if (this.refreshing) return;
      this.refreshing = true;
      this.refresh.toggleAttribute("disabled", true);
      this.refresh.textContent = "刷新中…";
      this.refreshError.textContent = "";
      try {
        await actions.refreshDevices();
      } catch (error) {
        this.refreshError.textContent = String(error);
      } finally {
        this.refreshing = false;
        this.refresh.textContent = "刷新设备";
        this.refresh.toggleAttribute("disabled", false);
      }
    });
    const sizes = el("div", { class: "settings-sizes" });
    this.setSize.addEventListener("click", () => void actions.changeScreenSize(false));
    this.resetSize.addEventListener("click", () => void actions.changeScreenSize(true));
    sizes.append(this.setSize, this.resetSize);
    this.fieldOf("f-size", "设备分辨率", "连接设备后可调整。")!.append(sizes);
    const build = el("dl");
    for (const [label, value] of [
      ["应用版本", this.version], ["提交号", this.revision], ["构建时间（本地）", this.builtAt],
    ] as const) {
      const pair = el("div");
      pair.append(el("dt", { text: label }), value);
      build.append(pair);
    }
    this.element.querySelector("#f-version")!.append(build);
    this.element.querySelector("#f-log")!.before(new EvidenceViewer(actions).element);
    this.setupReset();
  }

  private renderBuild({ buildInfo, mode }: SettingsPageState) {
    const key = JSON.stringify([mode, buildInfo]);
    if (key === this.buildKey) return;
    this.buildKey = key;
    const date = new Date((buildInfo?.builtAt ?? 0) * 1000);
    this.version.textContent = (buildInfo?.version || appVersion) + (mode === "mock" ? " · 模拟" : "");
    this.revision.textContent = buildInfo?.revision || "未知";
    this.builtAt.textContent = date.getTime() > 0
      ? date.toLocaleString("zh-CN", { year: "numeric", month: "2-digit", day: "2-digit",
          hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" })
      : "未知";
  }

  private setupReset() {
    const dialog = el("dialog", { "aria-labelledby": "reset-title" });
    const cancel = el("md-text-button", { text: "取消", autofocus: "" });
    const confirm = el("md-outlined-button", { text: "确认重置" });
    const buttons = el("div");
    buttons.append(cancel, confirm);
    dialog.append(el("h2", { text: "恢复默认设置？", id: "reset-title" }),
      el("p", { text: "将重置卡组草稿、当前战术和设备选择。保留已保存的方案，手机上的军队不会改变。" }), buttons);
    this.reset.addEventListener("click", () => dialog.showModal());
    cancel.addEventListener("click", () => dialog.close());
    confirm.addEventListener("click", () => {
      dialog.close();
      if (!this.reset.hasAttribute("disabled")) {
        const { savedPlans: _saved, ...defaults } = DEFAULT_SETTINGS;
        void this.persist(defaults);
      }
    });
    this.fieldOf("f-reset", "恢复默认设置", "断开连接后可重置。保留已保存的方案。")!
      .append(this.reset, dialog);
  }

  private renderDevice(state: SettingsPageState) {
    const { phase, panel } = state.status;
    const connected = phase === "ready" || phase === "running";
    const preferred = state.settings.preferredDevice;
    const selected = state.devices.find(d => d.address === preferred);
    const offline = !!preferred && !selected && !connected && phase !== "connecting";
    const options = state.devices.map(d => ({ value: d.address, label: d.label }));
    if (preferred && !selected) options.unshift({ value: preferred, label: preferred });
    if (!preferred && options.length) options.unshift({ value: "", label: "请选择设备" });
    const hint = connected ? "断开连接后可切换设备。" : offline
      ? "首选设备离线。恢复 ADB 连接后可直接重试，无需重新选择。"
      : preferred ? "连接时只使用指定的设备。" : "选择要连接的手机，再点击右上角连接设备。";
    const select = this.syncSelect("f-device", "首选设备", hint, options, preferred ?? "",
      value => { if (value) void this.persist({ preferredDevice: value }); }, "未检测到设备");
    if (select) select.disabled = connected || phase === "connecting" || state.linking || !state.devices.length || this.refreshing;
    this.element.querySelector("#f-device")!.classList.toggle("device-offline", offline);
    this.refresh.toggleAttribute("disabled", this.refreshing || state.linking || phase === "connecting");

    const disabled = phase !== "ready" || state.sizeBusy || state.readingClans || state.linking || !!state.runAction;
    this.setSize.toggleAttribute("disabled", disabled);
    this.resetSize.toggleAttribute("disabled", disabled);
    const size = panel || (connected ? "暂未读取分辨率" : "连接设备后可调整");
    this.fieldOf("f-size", "设备分辨率", state.sizeBusy ? "正在调整分辨率…"
      : state.readingClans ? "正在读取竞赛，读完恢复默认分辨率。"
      : size + "。挂机、读写卡组和读取竞赛时自动设为 1080×1920，按 1280×720 识别，结束后恢复默认。");
    this.syncSwitch("f-autostart", "连接后自动开始挂机", "启用后，成功连接设备就开始刷资源。",
      state.settings.autoStart, value => void this.persist({ autoStart: value }));
  }

  /** Controls are created the first time they are needed and only updated
      afterwards. Rebuilding them on every 250 ms poll made the outlined selects
      visibly flicker. */
  private fieldOf(id: string, title: string, hint?: string): HTMLElement | null {
    const field = this.element.querySelector<HTMLElement>(`#${id}`);
    if (!field) return null;
    if (!field.firstElementChild) {
      const left = el("div");
      left.append(el("div", { class: "k", text: title }), ...(hint ? [el("div", { class: "hint", text: hint })] : []));
      field.appendChild(left);
    } else if (hint !== undefined) {
      // The hint can be live text (which device is connected), so it updates too.
      const node = field.querySelector(".hint");
      if (node && node.textContent !== hint) node.textContent = hint;
    }
    return field;
  }

  /** The field's own heading is the visible label, so the select only carries an
      accessible one — a second copy inside the notch read as a duplicate.
      MWC derives the displayed text when the field first renders and does not
      refresh it for a later programmatic selection, so a select whose option list
      changed is rebuilt off-DOM with the choice already applied. MWC has no
      placeholder, so an unavailable choice shows as a disabled stand-in row. */
  private syncSelect(
    id: string,
    title: string,
    hint: string | undefined,
    options: Option[],
    value: string,
    onChange: (v: string) => void,
    emptyLabel: string,
  ) {
    const field = this.fieldOf(id, title, hint);
    if (!field) return null;
    const items = options.length ? options : [{ value: "-", label: emptyLabel }];
    const wanted = options.length ? value : "-";
    const signature = JSON.stringify(items);
    let select = field.querySelector<Select>("md-outlined-select");
    if (select?.dataset.items !== signature || select.value !== wanted) {
      const fresh = el("md-outlined-select") as Select;
      fresh.setAttribute("aria-label", title);
      fresh.disabled = !options.length;
      fresh.dataset.items = signature;
      fresh.addEventListener("change", () => onChange(fresh.value));
      for (const option of items) {
        const item = el("md-select-option");
        item.value = option.value;
        item.appendChild(el("div", { slot: "headline", text: option.label }));
        fresh.appendChild(item);
      }
      fresh.value = wanted;
      if (select) select.replaceWith(fresh);
      else field.appendChild(fresh);
      select = fresh;
    }
    return select;
  }

  private syncSwitch(id: string, title: string, hint: string | undefined, value: boolean, onChange: (v: boolean) => void) {
    const field = this.fieldOf(id, title, hint);
    if (!field) return null;
    let sw = field.querySelector<Switch>("md-switch");
    if (!sw) {
      sw = el("md-switch") as Switch;
      sw.setAttribute("aria-label", title);
      sw.addEventListener("change", () => onChange(sw!.selected));
      field.appendChild(sw);
    }
    if (sw.selected !== value) sw.selected = value;
    return sw;
  }

  private syncNumber(id: string, title: string, value: number, min: number, max: number, key: keyof LootFilter, disabled: boolean) {
    const field = this.fieldOf(id, title, key === "maxSkips" ? "用完次数后，下一位对手仍未达标或读不清时停止。" : undefined);
    if (!field) return;
    let input = field.querySelector<HTMLInputElement>("input");
    if (!input) {
      input = document.createElement("input");
      input.type = "number"; input.min = String(min); input.max = String(max); input.step = "1";
      input.setAttribute("aria-label", title);
      const control = input;
      input.addEventListener("change", () => {
        const number = control.valueAsNumber;
        control.setCustomValidity(Number.isSafeInteger(number) && number >= min && number <= max ? "" : `请输入 ${min}～${max} 的整数`);
        if (control.reportValidity()) this.updateLoot({ [key]: number });
      });
      field.append(input);
    }
    if (document.activeElement !== input) input.value = String(value);
    input.disabled = disabled;
  }

  render(state: SettingsPageState) {
    this.renderDevice(state);
    const busy = state.running || state.linking || !!state.runAction || state.status.phase === "connecting";
    const loot = state.settings.lootFilter ?? DEFAULT_SETTINGS.lootFilter;
    const enabled = this.syncSwitch("f-loot-enabled", "启用收益筛选", "停止后修改，下一次开始生效。战利品连续三次读不清会跳过对手，计入连续跳过上限。", loot.enabled, (v) => this.updateLoot({ enabled: v }));
    enabled?.toggleAttribute("disabled", busy);
    const adapt = this.syncSwitch("f-loot-adapt", "按仓库余量筛选",
      "需开启满仓停止。忽略已满资源，门槛不超过剩余容量，金水合计只算可存入部分。任一模式优先选择仍能存下完整门槛的资源。读数不可靠时沿用原条件。",
      loot.adaptToStorage, value => this.updateLoot({ adaptToStorage: value }));
    adapt?.toggleAttribute("disabled", busy || !loot.enabled || !state.settings.stopWhenFull);
    const mode = this.syncSelect("f-loot-mode", "条件关系", "只计算大于 0 的门槛，全部为 0 时不限制收益。",
      [{ value: "any", label: "任一条件满足就开战" }, { value: "all", label: "全部条件满足才开战" }],
      loot.matchAny ? "any" : "all", v => this.updateLoot({ matchAny: v === "any" }), "—");
    if (mode) mode.disabled = busy || !loot.enabled;
    for (const [id, title, key] of [
      ["gold", "最低金币", "minGold"], ["elixir", "最低圣水", "minElixir"],
      ["dark", "最低黑油", "minDark"], ["total", "最低金币＋圣水合计", "minGoldElixir"],
      ["skips", "连续跳过上限", "maxSkips"],
    ] as const) {
      this.syncNumber(`f-loot-${id}`, title, loot[key], key === "maxSkips" ? 1 : 0, key === "maxSkips" ? 1000 : 1000000000, key, busy || !loot.enabled);
    }

    const smart = state.settings.strategy === "smart-spread";
    const hint = smart
      ? "缩小镜头后，等居中画面稳定，再按仓库分布和可投放位置选边。判断不清时从左侧分散投放。无需开启收益筛选。"
      : presetHints[state.settings.strategy] + "。";
    const strategy = this.syncSelect(
      "f-strategy", "投放策略", "停止后切换，下次开始生效。" + hint,
      STRATEGY_OPTIONS,
      state.settings.strategy, (value) => void this.persist({ strategy: value as Strategy }), "—",
    );
    if (strategy) strategy.disabled = busy;
    const tactics = state.settings.tactics;
    this.fieldOf("f-tactics", "自定义战术", tactics.enabled
      ? `已启用 ${tactics.steps.length} 个步骤。` + (smart ? "按固定坐标投放，智能选边不生效。可在配卡页关闭自定义战术。" : "执行后按所选策略投放剩余卡牌。")
      : "未启用。可在配卡页的战术选项卡中设置投放顺序和位置。");
    const fullStop = this.syncSwitch("f-full-stop", "满仓后停止刷资源", "金币、圣水和黑油全部达到容量时停止；无法读取时提示并继续。", state.settings.stopWhenFull, (v) => void this.persist({ stopWhenFull: v }));
    if (fullStop) fullStop.toggleAttribute("disabled", busy);

    const entry = this.syncSelect(
      "f-entry",
      "任务入口",
      "常规挂机请保留 Main。切换入口可能跳过部分流程。",
      asOptions(state.nodes.length ? state.nodes : ["Main"]),
      state.settings.entry,
      (value) => void this.persist({ entry: value }),
      "未加载资源",
    );
    if (entry) entry.disabled = busy;
    this.syncSelect("f-interval", "画面刷新", undefined, REFRESH_RATES, String(state.settings.frameIntervalMs), (value) =>
      void this.persist({ frameIntervalMs: Number(value) }),
      "—",
    );
    this.syncSwitch("f-misses", "显示识别明细", undefined, state.settings.showMisses, (v) => void this.persist({ showMisses: v }));
    this.syncSwitch("f-overlay", "画面叠加命中框", undefined, state.settings.overlayHits, (v) => void this.persist({ overlayHits: v }));
    this.syncSwitch("f-record", "记录节点画面", "新录制的画面保留至多 500 张或 128 MiB，超过上限时清理最旧的录制。", state.settings.recordFrames, (v) => void this.persist({ recordFrames: v }));
    this.syncSelect(
      "f-theme",
      "外观",
      undefined,
      THEME_MODES,
      state.settings.themeMode,
      (value) => {
        void this.persist({ themeMode: value as ThemeMode });
      },
      "跟随系统",
    );

    this.fieldOf("f-log", "日志目录", state.paths.logDir || "暂未获取");
    this.renderBuild(state);
    this.reset.toggleAttribute("disabled", busy || state.status.phase === "ready");
  }
}
