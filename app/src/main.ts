/* Bundled, not a CDN link: the shipped .app has to render offline, and a missing
   icon font shows the literal glyph names ("play_arrow") instead of icons. */
import "@material-symbols/font-400/outlined.css";
import "@fontsource/roboto/400.css";
import "@fontsource/roboto/500.css";
import "./styles.css";
import "@material/web/button/filled-button.js";
import "@material/web/button/outlined-button.js";
import "@material/web/button/text-button.js";
import "@material/web/fab/fab.js";
import "@material/web/chips/assist-chip.js";
import "@material/web/icon/icon.js";
import "@material/web/switch/switch.js";
import "@material/web/select/outlined-select.js";
import "@material/web/select/select-option.js";

import type { ArmyCard, BuildInfo, MetricsSnapshot, EngineApi, Frame, NodeEvent, Paths, Phase, Settings, Status } from "./api";
import { DEFAULT_SETTINGS, formatUptime } from "./api";
import { applyTheme } from "./theme";
import { el } from "./dom";
import { RunPage } from "./pages/run-page";
import { StatsPage } from "./pages/stats-page";
import { ArmyPage } from "./pages/army-page";
import { ClanGamesPage } from "./pages/clan-games-page";
import { SettingsPage } from "./pages/settings-page";
import { runStage } from "./battle-panel";
import { SettingsQueue, mergeSettings, requireDevice, selectAddress, type SettingsPatch } from "./session";

const stateLabels: Record<Phase, string> = {
  idle: "未连接",
  connecting: "连接中",
  ready: "已连接",
  running: "已连接",
  error: "出错",
};

const idle: Status = { phase: "idle", detail: "", battles: 0, uptimeMs: 0, currentNode: "", panel: "", clanGamesStatus: null };

const state = {
  page: "run" as "run" | "stats" | "settings" | "army" | "clan",
  status: idle,
  buildInfo: null as BuildInfo | null,
  history: [] as MetricsSnapshot[],
  historyError: "",
  settings: { ...DEFAULT_SETTINGS } as Settings,
  events: [] as NodeEvent[],
  frame: null as Frame | null,
  devices: [] as { label: string; address: string }[],
  paths: { logDir: "" } as Paths,
  nodes: [] as string[],
  cards: [] as ArmyCard[],
  error: "",
  runAction: null as "starting" | "stopping" | null,
  runError: "",
  pollError: "",
  frameError: "",
  autoConnect: false,
  readingClans: false,
};

async function loadApi(): Promise<EngineApi> {
  const inTauri = "__TAURI_INTERNALS__" in window;
  // ?mock=1 lets the real Tauri window run on the fake engine, so layout can be
  // checked in WKWebView (which sizes things differently from Chrome) without a
  // device and without clicking anything.
  const forceMock = import.meta.env.DEV && new URLSearchParams(location.search).get("mock") === "1";
  if (inTauri && !forceMock) {
    const { invoke } = await import("@tauri-apps/api/core");
    const call = <T>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args);
    return {
      mode: "tauri",
      buildInfo: () => call("build_info"),
      history: () => call("history"),
      readClanGames: () => call("read_clan_games"),
      listEvidence: () => call("list_evidence"),
      readEvidence: id => call("read_evidence", { id }),
      devices: () => call("devices"),
      nodes: () => call("nodes"),
      recognizedCards: readAt => call("recognized_cards", { readAt }),
      analyzeBattle: dataUrl => call("analyze_battle", { dataUrl }),
      armyCards: () => call("army_cards"),
      readArmy: () => call("read_army"),
      readArmyResult: () => call("read_army_result"),
      applyArmy: () => call("apply_army"),
      settings: () => call("settings"),
      paths: () => call<Paths>("paths"),
      saveSettings: (next) => call("save_settings", { next }),
      connect: () => call("connect"),
      disconnect: () => call("disconnect"),
      setScreenSize: (reset) => call("screen_size", { reset }),
      start: () => call("start"),
      stop: () => call("stop"),
      status: () => call("status"),
      frame: () => call("frame"),
      events: () => call("events"),
    };
  }
  if (import.meta.env.DEV) {
    const { createMockApi } = await import("./mock");
    return createMockApi();
  }
  throw new Error("非 Tauri 环境且非开发构建");
}

let api: EngineApi;

/** Swap a label in place; rebuilding the button on every 4 Hz render flickered. */
function setLabel(host: HTMLElement, className: string, text: string) {
  let node = host.querySelector(`.${className}`);
  if (!node) {
    node = el("span", { class: className });
    host.appendChild(node);
  }
  if (node.textContent !== text) node.textContent = text;
}

const ui = {
  title: el("h1", { text: "挂机刷资源", id: "page-title" }),
  chip: el("span", { id: "status-note", role: "status" }),
  dismiss: el("button", { id: "dismiss-error", type: "button", text: "×", "aria-label": "关闭操作错误提示" }),
  meta: el("span", { class: "meta", id: "run-meta", text: "" }),
  link: el("md-outlined-button", { id: "btn-link" }),
  pages: {} as Record<string, HTMLElement>,
};

const writes = new SettingsQueue();
const runPage = new RunPage({ toggleRun, changeScreenSize });
let armyAction: "read" | "apply" | null = null;
let armyStarting = false;
let linking = false;
let sizeBusy = false;
let generation = 0;

function phoneBusy() {
  return linking || sizeBusy || armyStarting || state.readingClans;
}

function save(next: SettingsPatch) {
  return writes.enqueue(async () => {
    const previous = state.settings.preferredDevice;
    state.settings = await api.saveSettings(mergeSettings(state.settings, next));
    if (next.themeMode) applyTheme(state.settings.themeMode);
    if (previous !== state.settings.preferredDevice) armyPage.clearPhoneArmy();
    if (!state.settings.frameIntervalMs) { generation++; clearFrame(); }
    render();
  });
}

async function operateArmy(action: "read" | "apply") {
  if (armyAction || state.runAction || phoneBusy() || state.status.phase !== "ready") return;
  try {
    state.error = state.runError = "";
    armyStarting = true;
    armyAction = action;
    generation++;
    await writes.idle();
    state.status = action === "read" ? await api.readArmy() : await api.applyArmy();
    state.events.length = 0;
  } catch (err) {
    armyAction = null;
    state.error = String(err);
  }
  armyStarting = false;
  render();
}

const armyPage = new ArmyPage(save, () => operateArmy("apply"), toggleRun, () => operateArmy("read"), dataUrl => api.analyzeBattle(dataUrl));
const clanPage = new ClanGamesPage(async () => {
  // The synchronous capture temporarily owns the phone without entering "running".
  state.readingClans = true;
  generation++;
  try {
    render();
    return await api.readClanGames();
  } finally {
    state.readingClans = false;
    render();
  }
}, enabled => persist({ autoClanGames: enabled }));
const statsPage = new StatsPage();
const settingsPage = new SettingsPage(persist, {
  refreshDevices, changeScreenSize,
  listEvidence: () => api.listEvidence(),
  readEvidence: id => api.readEvidence(id),
});

function clearFrame() {
  state.frame = null;
  state.frameError = "";
  runPage.clearPreview();
}

function buildShell() {
  const app = el("div", { class: "shell" });
  const rail = el("nav", { class: "rail", id: "rail" });
  for (const [key, icon, label] of [
    ["run", "play_arrow", "挂机"],
    ["army", "style", "配卡"],
    ["clan", "emoji_events", "竞赛"],
    ["stats", "insights", "战果"],
    ["settings", "settings", "设置"],
  ] as const) {
    const item = el("button", { class: "rail-item", "data-page": key });
    const pill = el("span", { class: "icon" });
    pill.appendChild(el("md-icon", { text: icon }));
    item.append(pill, el("span", { text: label }));
    item.addEventListener("click", () => go(key));
    rail.appendChild(item);
  }

  const topbar = el("div", { class: "topbar" });
  const linkLabel = el("span", { class: "swap" });
  linkLabel.append(el("span", { class: "state", text: "未连接" }), el("span", { class: "action", text: "连接设备" }));
  ui.link.append(linkLabel);
  ui.link.addEventListener("click", () => {
    const connected = state.status.phase === "ready" || state.status.phase === "running";
    void (connected ? disconnectNow() : connect());
  });
  ui.dismiss.addEventListener("click", () => {
    state.error = state.runError = "";
    render();
  });
  topbar.append(ui.title, el("span", { class: "grow" }), ui.meta, ui.chip, ui.dismiss, ui.link);

  const main = el("div", { class: "main" });
  ui.pages.run = runPage.element;
  ui.pages.army = armyPage.element;
  ui.pages.clan = clanPage.element;
  ui.pages.stats = statsPage.element;
  ui.pages.settings = settingsPage.element;

  const body = el("div", { class: "page", id: "page-run" });
  body.appendChild(ui.pages.run);
  main.append(topbar, body);
  app.append(rail, main);
  document.body.appendChild(app);
  go(state.page);
}

async function persist(next: SettingsPatch) {
  try {
    await save(next);
    state.error = "";
  } catch (err) { state.error = String(err); }
  render();
}

async function refreshDevices() {
  state.devices = await api.devices();
  await writes.idle();
  const preferred = state.settings.preferredDevice;
  const address = selectAddress(state.devices, preferred);
  if (!preferred && address) await save({ preferredDevice: address });
  render();
}

async function connect() {
  if (phoneBusy()) return;
  linking = true;
  generation++;
  state.error = state.runError = "";
  render();
  try {
    await refreshDevices();
    requireDevice(state.devices, state.settings.preferredDevice);
    state.events.length = 0;
    state.status = await api.connect();
    state.nodes = await api.nodes();
  } catch (err) {
    state.error = err instanceof Error ? err.message : String(err);
  } finally {
    linking = false;
    render();
  }
}

async function disconnectNow() {
  if (phoneBusy() || state.status.phase === "running") return;
  linking = true;
  generation++;
  state.error = state.runError = "";
  render();
  try {
    state.status = await api.disconnect();
    clearFrame();
    armyPage.clearPhoneArmy();
  } catch (err) {
    state.error = String(err);
  } finally {
    linking = false;
    render();
  }
}

/** Manual overrides share the same device as the automatic resolution changes. */
async function changeScreenSize(reset: boolean) {
  if (state.status.phase !== "ready" || state.status.connectionFailures || state.runAction || phoneBusy()) return;
  state.error = "";
  generation++;
  sizeBusy = true;
  render();
  try {
    await api.setScreenSize(reset);
    clearFrame();
    state.status = await api.status();
  } catch (err) {
    state.error = String(err);
  }
  sizeBusy = false;
  render();
}

function renderConnection() {
  const phase = state.status.phase;
  const connected = phase === "ready" || phase === "running";
  // Swap text in place: rebuilding the button on every 4 Hz render flickered.
  setLabel(ui.link, "state", linking ? (connected ? "断开中…" : "连接中…") : stateLabels[phase]);
  ui.link.classList.toggle("linked", connected && !linking);
  ui.link.title = phase === "running" ? "停止当前任务后可断开设备" : "";
  setLabel(ui.link, "action", connected ? "断开连接" : "连接设备");
  ui.link.toggleAttribute("disabled", phoneBusy() || phase === "running" || phase === "connecting" || state.runAction !== null);
}

async function toggleRun() {
  if (state.runAction || phoneBusy()) return;
  const stopping = state.status.phase === "running";
  if (!stopping && (state.status.phase !== "ready" || armyAction)) return;
  state.error = "";
  state.runError = "";
  state.runAction = stopping ? "stopping" : "starting";
  generation++;
  if (!stopping) {
    state.events.length = 0;
    clearFrame();
  }
  render();
  try {
    if (!stopping) await writes.idle();
    state.status = stopping ? await api.stop() : await api.start();
    if (stopping) {
      armyAction = null;
      void refreshHistory();
    }
  } catch (err) {
    state.runError = String(err);
  } finally {
    state.runAction = null;
    render();
  }
}

let historyRequest = 0;
async function refreshHistory() {
  const request = ++historyRequest;
  try {
    const history = await api.history();
    if (request !== historyRequest) return;
    state.history = history;
    state.historyError = "";
  } catch (err) {
    if (request !== historyRequest) return;
    state.historyError = String(err);
  }
  if (state.page === "stats") render();
}

function go(page: string) {
  if (page === "stats") void refreshHistory();
  state.page = page as typeof state.page;
  for (const item of document.querySelectorAll<HTMLElement>(".rail-item")) {
    item.setAttribute("aria-current", String(item.dataset.page === page));
  }
  const titles: Record<string, string> = { run: "挂机刷资源", stats: "战果", settings: "设置", army: "自定义配卡", clan: "部落竞赛" };
  ui.title.textContent = titles[page];
  // The action row lives inside the run page, so switching pages hides it.
  const body = document.querySelector<HTMLElement>(".page")!;
  body.id = "page-" + page;
  body.replaceChildren(ui.pages[page]);
  body.scrollTop = 0;
  render();
}

function render() {
  const phase = state.status.phase;
  const { taskError, connectionFailures, watchdogWarning, detail } = state.status;
  let warning = watchdogWarning;
  if (connectionFailures) {
    if (state.runAction === "stopping") warning = "设备连接中断，正在停止任务";
    else if (connectionFailures < 3) warning = `设备连接不稳定，正在复查（${connectionFailures}/3）`;
    else if (phase === "running") warning = state.runError || "无线连接中断，正在重连原设备，可手动停止";
    else warning = taskError || "设备连接中断，正在复查原设备";
  }
  const problem = warning || state.runError || state.error || (state.runAction === "starting" ? "" : taskError)
    || state.pollError || state.frameError || (phase === "error" ? detail : "");
  ui.chip.textContent = problem || "";
  ui.chip.title = problem || "";
  ui.dismiss.hidden = !!warning || !(state.runError || state.error);
  ui.chip.classList.toggle("error", Boolean(problem));
  const device = state.devices.find(d => d.address === state.settings.preferredDevice);
  const connected = phase === "ready" || phase === "running";
  const summary = phase === "running" && state.page !== "run"
    ? `${formatUptime(state.status.uptimeMs)} · ${runStage(state.status, state.events)}`
    : connected ? device?.label || state.settings.preferredDevice : "";
  const result = (phase === "ready" && detail !== device?.label && detail !== state.settings.preferredDevice) || phase === "idle" ? detail : "";
  ui.meta.textContent = problem ? "" : state.readingClans ? "正在读取部落竞赛…" : result || summary || "";
  if (ui.meta.title !== ui.meta.textContent) ui.meta.title = ui.meta.textContent;

  renderConnection();
  // Invalidate any snapshot, even on another tab, if the device disconnects.
  clanPage.update(state.status, state.settings.preferredDevice,
    linking || sizeBusy || !!armyAction || !!state.runAction || !!state.pollError, state.settings.autoClanGames);

  if (probing) probeLayout();
  if (state.page === "run") {
    runPage.render({ ...state, sizeBusy: phoneBusy() });
  } else if (state.page === "army") {
    armyPage.render(state);
  } else if (state.page === "clan") {
    clanPage.render();
  } else if (state.page === "stats") {
    statsPage.render(state);
  } else {
    settingsPage.render({ ...state, sizeBusy, linking, mode: api.mode, running: phase === "running" });
  }
}

let lastFrameAt = 0;
let frameInFlight = false;
let tickInFlight = false;

async function requestFrame() {
  if (frameInFlight || !state.settings.frameIntervalMs || Date.now() - lastFrameAt < state.settings.frameIntervalMs) return;
  const current = generation;
  frameInFlight = true;
  lastFrameAt = Date.now();
  try {
    const frame = await api.frame();
    if (current !== generation || !state.settings.frameIntervalMs) return;
    if (frame) {
      state.frame = { ...frame, receivedAt: Date.now() };
      state.frameError = "";
    }
  } catch (err) {
    if (current === generation) state.frameError = String(err);
  } finally { frameInFlight = false; }
}

async function tick() {
  if (tickInFlight || phoneBusy() || state.runAction) return;
  const current = generation;
  tickInFlight = true;
  try {
    const status = await api.status();
    if (current !== generation) return;
    // A slow stop can finish after the command has timed out. Show the final
    // outcome (including a failed screen reset) once the worker reports it.
    if (state.status.phase === "running" && status.phase !== "running") state.runError = "";
    if (status.cardsReadAt && !status.recognizedCards) {
      if (state.status.cardsReadAt === status.cardsReadAt) status.recognizedCards = state.status.recognizedCards;
      if (!status.recognizedCards) {
        status.recognizedCards = await api.recognizedCards(status.cardsReadAt).catch(() => undefined);
        if (current !== generation) return;
      }
    }
    if (state.status.metrics?.active && !status.metrics?.active) void refreshHistory();
    if (status.phase === "idle" || status.phase === "connecting" || status.phase === "error") {
      if (state.status.phase !== status.phase) {
        if (status.phase === "idle" && state.status.phase !== "connecting") {
          state.devices = state.devices.filter(d => d.address !== state.settings.preferredDevice);
        }
        generation++;
        clearFrame();
        armyPage.clearPhoneArmy();
        armyAction = null;
      }
      state.status = status;
      state.pollError = "";
      return;
    }
    state.status = status;
    const incoming = await api.events();
    if (current !== generation) return;
    if (incoming.length) {
      state.events.push(...incoming);
      if (state.events.length > 400) state.events.splice(0, state.events.length - 400);
    }
    if (armyAction && status.phase === "ready") {
      const action = armyAction;
      armyAction = null;
      if (action === "read" && status.armyReadComplete) {
        await writes.enqueue(async () => {
          state.settings = await api.readArmyResult();
          armyPage.recordPhoneArmy(state.settings.army, state.settings.preferredDevice);
        }).catch(err => { state.error = String(err); });
      } else if (action === "apply" && status.detail.startsWith("配卡完成")) {
        armyPage.recordPhoneArmy(state.settings.army, state.settings.preferredDevice);
      }
    }
    if (current === generation && (state.page === "run" || state.page === "army")) void requestFrame();
    state.pollError = "";
  } catch (err) {
    state.pollError = String(err);
  } finally {
    tickInFlight = false;
    render();
  }
}

/** Dev-only URL overrides so a headless screenshot run can target one page and
    one appearance without a pointer. */
function devOverrides() {
  if (!import.meta.env.DEV) return false;
  const params = new URLSearchParams(location.search);
  // With ?probe=1 the live layout numbers go into the window title, so a real
  // WKWebView screenshot can be measured instead of guessed at from Chrome.
  probing = params.get("probe") === "1";
  const page = params.get("page");
  if (page === "run" || page === "stats" || page === "settings" || page === "army" || page === "clan") state.page = page;
  const theme = params.get("theme");
  if (theme === "light" || theme === "dark" || theme === "system") state.settings.themeMode = theme;
  if (params.get("connect") === "1") state.autoConnect = true;
  return params.get("run") === "1";
}

async function boot() {
  api = await loadApi();
  state.settings = await api.settings();
  const startImmediately = devOverrides();
  applyTheme(state.settings.themeMode);
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
    if (state.settings.themeMode === "system") applyTheme("system");
  });
  state.buildInfo = await api.buildInfo().catch(() => null);
  buildShell();
  window.addEventListener("pagehide", () => runPage.dispose(), { once: true });
  state.paths = await api.paths();
  await refreshDevices().catch(err => { state.error = String(err); });
  state.nodes = await api.nodes();
  state.cards = await api.armyCards();
  render();
  if (startImmediately) {
    await connect();
    await toggleRun();
  } else if (state.autoConnect) {
    await connect();
  }
  window.setInterval(() => void tick(), 250);
}

/** Dev-only seam: the in-app browser can freeze timers, so tests call tick()
    directly instead of waiting for the interval. */
if (import.meta.env.DEV) {
  (window as unknown as Record<string, unknown>).__maacoc = {
    tick: () => tick(),
    state,
    go,
  };
}

/** `?probe=1` publishes the layout metrics as the document title, which a
    headless `--dump-dom` run can read without a developer console. */
let probing = false;

function probeLayout() {
  if (!probing) return;
  const box = (selector: string) => {
    const node = document.querySelector(selector);
    if (!node) return "-";
    const r = node.getBoundingClientRect();
    return `${Math.round(r.top)}..${Math.round(r.bottom)} (h${Math.round(r.height)})`;
  };
  const page = document.querySelector(".page");
  const timeline = document.getElementById("timeline");
  let readout = document.getElementById("probe-box");
  if (!readout) {
    readout = el("div", { id: "probe-box" });
    readout.style.cssText =
      "position:fixed;left:96px;top:70px;z-index:999;padding:6px 9px;border-radius:6px;" +
      "background:#000c;color:#7cfc00;font:12px/1.45 ui-monospace,Menlo,monospace;white-space:pre;pointer-events:none";
    document.body.appendChild(readout);
  }
  readout.textContent = [
    `viewport      ${innerWidth} x ${innerHeight}`,
    `.page         ${box(".page")}  client ${page?.clientHeight} scroll ${page?.scrollHeight}`,
    `.run-grid     ${box(".run-grid")}`,
    `.card.grow    ${box(".card.grow")}`,
    `.timeline-card ${box(".timeline-card")}`,
    `.timeline     h${timeline?.clientHeight} scrollH ${timeline?.scrollHeight}`,
  ].join("\n");
}

boot()
  .then(probeLayout)
  .catch((err) => {
    // A silent exception here leaves a blank window with nothing to read.
    document.body.textContent = `界面启动失败: ${String(err)}`;
  });
