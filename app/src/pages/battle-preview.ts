import { el } from "../dom.ts";

type Point = [number, number];

export interface BattleAnalysis {
  preparation: boolean;
  buildings: { kind: string; center: Point }[];
  boundary: { polygon: Point[]; candidates: Point[] } | null;
  side: "left" | "right" | null;
  steps: { label: string; point: Point }[];
  summary: string;
}

const width = 1280, height = 720;
const resources = [
  ["gold", "金币", "#ffda42"],
  ["elixir", "圣水", "#ff80de"],
  ["dark", "黑油", "#bcabff"],
] as const;
const boundaryColor = "#64f4ff";
const candidateColor = "#adff8e";

// Check the IHDR dimensions before allocating memory for the decoded image.
export async function checkPreviewPng(file: Blob): Promise<void> {
  if (file.size > 16 * 1024 * 1024) throw new Error("图片超过 16 MiB，请缩小后再试。");
  const bytes = new Uint8Array(await file.slice(0, 24).arrayBuffer());
  const header = [137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82];
  if (bytes.length !== 24 || !header.every((b, i) => bytes[i] === b)) throw new Error("请选择 PNG 截图。");
  const view = new DataView(bytes.buffer);
  const w = view.getUint32(16), h = view.getUint32(20);
  if (w < width || w > 3840 || w * height !== h * width) {
    throw new Error("请选择 1280×720 至 3840×2160 的 16∶9 横屏截图。");
  }
}

async function loadFrame(file: File, ctx: CanvasRenderingContext2D) {
  await checkPreviewPng(file);
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    ctx.clearRect(0, 0, width, height);
    ctx.drawImage(image, 0, 0, width, height);
  } catch {
    throw new Error("无法解码图片，请重新截取 PNG。");
  } finally {
    URL.revokeObjectURL(url);
  }
}

function annotate(ctx: CanvasRenderingContext2D, result: BattleAnalysis, legend: HTMLElement) {
  function key(text: string, color: string, symbol: string) {
    const item = el("span");
    const icon = el("b", { text: symbol, "aria-hidden": "true" });
    icon.style.color = color;
    item.append(icon, text);
    legend.append(item);
  }
  ctx.save();
  ctx.shadowColor = "#000";
  ctx.shadowBlur = 5;
  ctx.lineWidth = 4;
  const boundary = result.boundary;
  if (boundary && boundary.polygon.length >= 3) {
    key("边界", boundaryColor, "┄");
    ctx.strokeStyle = boundaryColor;
    ctx.setLineDash([12, 7]);
    ctx.beginPath();
    for (const point of boundary.polygon) ctx.lineTo(...point);
    ctx.closePath();
    ctx.stroke();
    ctx.setLineDash([]);
  }
  if (boundary?.candidates.length) {
    key("候选点", candidateColor, "+");
    ctx.strokeStyle = candidateColor;
    ctx.beginPath();
    for (const [x, y] of boundary.candidates) {
      ctx.moveTo(x - 7, y);
      ctx.lineTo(x + 7, y);
      ctx.moveTo(x, y - 7);
      ctx.lineTo(x, y + 7);
    }
    ctx.stroke();
  }
  for (const [kind, label, color] of resources) {
    const found = result.buildings.filter(b => b.kind === kind);
    key(label + " " + found.length, color, "○");
    ctx.strokeStyle = color;
    for (const building of found) {
      ctx.beginPath();
      ctx.arc(...building.center, 18, 0, Math.PI * 2);
      ctx.stroke();
    }
  }
  ctx.restore();
}

// Multiple steps can target the same point. Only mark the selected step.
function renderSteps(result: BattleAnalysis, marker: HTMLElement, steps: HTMLElement) {
  marker.hidden = true;
  steps.replaceChildren();
  if (!result.steps.length) return;
  let selected: HTMLButtonElement | undefined;
  result.steps.forEach(({ label, point: [x, y] }, i) => {
    const button = el("button", { type: "button", text: (i + 1) + " · " + label, "aria-pressed": "false" });
    const select = () => {
      selected?.setAttribute("aria-pressed", "false");
      button.setAttribute("aria-pressed", "true");
      selected = button;
      marker.textContent = String(i + 1);
      marker.style.left = x / width * 100 + "%";
      marker.style.top = y / height * 100 + "%";
      marker.hidden = false;
    };
    button.onclick = select;
    steps.append(button);
    if (i === 0) select();
  });
}

export class BattlePreview {
  readonly element = el("details", { class: "battle-preview" });

  private readonly choose = el("button", { type: "button", text: "选择截图" });
  private analyzing = false;
  private busy = false;

  setBusy(busy: boolean) {
    this.busy = busy;
    this.choose.disabled = busy || this.analyzing;
    this.choose.title = busy ? "当前任务结束后可分析截图" : "";
  }

  constructor(analyze: (dataUrl: string) => Promise<BattleAnalysis>) {
    const file = el("input", { type: "file", accept: "image/png", hidden: "" });
    const choose = this.choose;
    const toolbar = el("div", { class: "army-toolbar" });
    toolbar.append(file, choose, el("span", { class: "muted", text: "战斗准备画面 · PNG · 16∶9 · 720p 至 4K · 最大 16 MiB。仅本地分析，不执行投放。" }));
    const status = el("p", { role: "status" });
    const output = el("div", { hidden: "" });
    const map = el("div", { class: "battle-preview-map" });
    const canvas = el("canvas", { width: String(width), height: String(height), role: "img", "aria-label": "资源建筑与投放位置" });
    const marker = el("span", { class: "tactic-marker active", "aria-hidden": "true" });
    const legend = el("div", { class: "battle-preview-legend" });
    const steps = el("div", { class: "battle-preview-steps", role: "group", "aria-label": "按投放顺序查看落点" });
    map.append(canvas, marker);
    output.append(legend, map, steps);
    this.element.append(el("summary", { text: "离线战术预览" }), toolbar, status, output);
    choose.onclick = () => file.click();
    file.onchange = async () => {
      const image = file.files?.[0];
      if (!image || choose.disabled) return;
      file.value = "";
      this.analyzing = true;
      this.setBusy(this.busy);
      output.hidden = true;
      status.className = "";
      status.textContent = "正在分析截图…";
      try {
        const ctx = canvas.getContext("2d");
        if (!ctx) throw new Error("无法创建预览画布。");
        await loadFrame(image, ctx);
        const result = await analyze(canvas.toDataURL("image/png"));
        legend.replaceChildren();
        annotate(ctx, result, legend);
        renderSteps(result, marker, steps);
        const direction = result.side === "left" ? "左侧进攻" : result.side === "right" ? "右侧进攻" : "";
        status.textContent = [result.preparation ? direction : "未识别到战斗准备界面", result.summary].filter(Boolean).join(" · ");
        output.hidden = false;
      } catch (error) {
        status.className = "army-error";
        status.textContent = error instanceof Error ? error.message : String(error);
      } finally {
        this.analyzing = false;
        this.setBusy(this.busy);
      }
    };
  }
}
