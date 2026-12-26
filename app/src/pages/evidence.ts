import { el } from "../dom";
import "./evidence.css";

export interface EvidenceItem {
  id: string;
  capturedAtMs: number;
  bytes: number;
}

export interface EvidenceApi {
  listEvidence(): Promise<EvidenceItem[]>;
  readEvidence(id: string): Promise<string>;
}

const localTime = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric", month: "2-digit", day: "2-digit",
  hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false,
});

/** Load metadata only when opened. Keep one picture and drop it on close. */
export class EvidenceViewer {
  readonly element = el("div", { class: "field", id: "f-evidence" });
  private readonly dialog = el("dialog", { class: "evidence-viewer", "aria-labelledby": "evidence-title" });
  private readonly preview = el("div", { class: "evidence-preview", role: "status" });
  private readonly caption = el("span", { class: "evidence-caption", "aria-live": "polite" });
  private readonly back = el("button", { type: "button", text: "上一张" });
  private readonly next = el("button", { type: "button", text: "下一张" });
  private readonly refresh = el("button", { type: "button", text: "刷新" });
  private items: EvidenceItem[] = [];
  private index = 0;
  private generation = 0;

  constructor(private readonly api: EvidenceApi) {
    const info = el("div");
    info.append(el("div", { class: "k", text: "挂机异常截图" }),
      el("div", { class: "hint", text: "流程长时间未推进时保存缓存画面。本机最多保留 4 张，合计 8 MiB。" }));
    const open = el("md-text-button", { text: "查看截图", "aria-haspopup": "dialog" });
    const title = el("h2", { id: "evidence-title", text: "挂机异常截图" });
    const close = el("button", { type: "button", text: "关闭", autofocus: "" });
    const top = el("div", { class: "evidence-row" });
    const bottom = el("div", { class: "evidence-row" });
    top.append(title, this.refresh, close);
    bottom.append(this.caption, this.back, this.next);
    this.dialog.append(top, this.preview, bottom);
    this.element.append(info, open, this.dialog);
    open.addEventListener("click", () => {
      this.dialog.showModal();
      void this.load();
    });
    this.dialog.addEventListener("close", () => {
      this.generation++;
      this.items = [];
      this.preview.replaceChildren();
    });
    this.dialog.addEventListener("keydown", (event) => {
      if (event.key === "ArrowLeft") this.back.click();
      if (event.key === "ArrowRight") this.next.click();
    });
    close.addEventListener("click", () => this.dialog.close());
    this.refresh.addEventListener("click", () => void this.load());
    this.back.addEventListener("click", () => void this.show(this.index - 1));
    this.next.addEventListener("click", () => void this.show(this.index + 1));
  }

  private controls(busy: boolean) {
    this.refresh.disabled = busy;
    this.back.disabled = busy || this.index === 0;
    this.next.disabled = busy || this.index + 1 >= this.items.length;
  }

  private async load() {
    const generation = ++this.generation;
    this.index = 0;
    this.items = [];
    this.caption.textContent = "";
    this.preview.textContent = "正在查找截图…";
    this.controls(true);
    try {
      const items = await this.api.listEvidence();
      if (generation !== this.generation) return;
      this.items = items;
      if (items.length) return void this.show(0);
      this.preview.textContent = "暂无挂机异常截图";
    } catch (err) {
      if (generation === this.generation) this.preview.textContent = `无法获取截图列表，${String(err)}`;
    } finally {
      if (generation === this.generation) this.controls(false);
    }
  }

  private async show(index: number) {
    const item = this.items[index];
    if (!item) return;
    const generation = ++this.generation;
    this.index = index;
    this.controls(true);
    this.preview.textContent = "正在读取截图…";
    const time = localTime.format(item.capturedAtMs);
    this.caption.textContent = `${index + 1} / ${this.items.length}　${time}　${Math.ceil(item.bytes / 1024)} KiB`;
    try {
      const url = await this.api.readEvidence(item.id);
      if (generation !== this.generation) return;
      const image = el("img", { alt: `${time} 挂机异常画面`, src: url });
      await image.decode();
      if (generation === this.generation) this.preview.replaceChildren(image);
    } catch (err) {
      if (generation === this.generation) this.preview.textContent = `无法显示截图，${String(err)}`;
    } finally {
      if (generation === this.generation) this.controls(false);
    }
  }
}
