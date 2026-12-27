import { test } from "node:test";
import assert from "node:assert/strict";
import { DEFAULT_SETTINGS } from "../src/api.ts";
import { selectAddress, requireDevice, SettingsQueue, mergeSettings } from "../src/session.ts";

test("只有另一台设备在线时，保留首选地址且不连接", () => {
  const list = [{ label: "same model", address: "10.0.0.16:5555" }];
  assert.equal(selectAddress(list, "10.0.0.1"), "10.0.0.1");
  for (const devices of [[], list]) {
    assert.throws(() => requireDevice(devices, "10.0.0.1"), { message: "首选设备 10.0.0.1 离线，请恢复 ADB 连接后重试" });
  }
  assert.equal(requireDevice(list, list[0].address), list[0].address);
  assert.throws(() => requireDevice([], null), /ADB/);
  assert.equal(requireDevice(list, null), list[0].address);
  list.push({ ...list[0], address: "second" });
  assert.throws(() => requireDevice(list, null), /选择/);
  assert.equal(requireDevice(list, "second"), "second");
});

test("连续修改筛选设置按顺序合并，单次写入失败不阻塞后续保存", async () => {
  const queue = new SettingsQueue();
  let state = DEFAULT_SETTINGS;
  const a = queue.enqueue(async () => {
    await new Promise(resolve => setTimeout(resolve, 10));
    state = mergeSettings(state, { lootFilter: { minGold: 123 } });
  });
  const b = queue.enqueue(async () => { throw new Error("failed"); });
  const c = queue.enqueue(async () => { state = mergeSettings(state, { lootFilter: { minDark: 456 } }); });
  await Promise.all([a, assert.rejects(b, /failed/), c]);
  assert.deepEqual(state.lootFilter, { ...DEFAULT_SETTINGS.lootFilter, minGold: 123, minDark: 456 });
});
