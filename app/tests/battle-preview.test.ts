import assert from "node:assert/strict";
import test from "node:test";
import { checkPreviewPng } from "../src/pages/battle-preview.ts";

function header(width: number, height: number) {
  const bytes = new Uint8Array(24);
  bytes.set([137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82]);
  const view = new DataView(bytes.buffer);
  view.setUint32(16, width);
  view.setUint32(20, height);
  return new Blob([bytes]);
}

test("battle preview accepts 720p and downscalable 16:9 PNG headers", async () => {
  for (const [w, h] of [[1280, 720], [1920, 1080], [3840, 2160]]) {
    await checkPreviewPng(header(w, h));
  }
});

test("battle preview rejects distorted or excessive images before decoding", async () => {
  for (const [w, h] of [[640, 360], [1080, 1920], [1600, 720], [7680, 4320]]) {
    await assert.rejects(checkPreviewPng(header(w, h)), /16∶9/);
  }
  const cap = new Blob([header(1280, 720), new Uint8Array(16 * 1024 * 1024 - 24)]);
  await checkPreviewPng(cap);
  await assert.rejects(checkPreviewPng(new Blob([cap, "x"])), /16 MiB/);
});

test("battle preview checks signature and IHDR even with a PNG MIME type", async () => {
  const valid = header(1280, 720);
  await assert.rejects(checkPreviewPng(valid.slice(0, 23)), /PNG/);
  await assert.rejects(checkPreviewPng(new Blob([new Uint8Array(24)], { type: "image/png" })), /PNG/);
  await assert.rejects(checkPreviewPng(new Blob([valid.slice(0, 12), "IDAT", valid.slice(16)])), /PNG/);
});
