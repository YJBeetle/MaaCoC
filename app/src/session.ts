import type { DeviceItem, Settings } from "./api";

// Keep the saved address even when a different phone is the only one online.
export function selectAddress(devices: DeviceItem[], preferred: string | null) {
  return preferred || (devices.length === 1 ? devices[0].address : null);
}

export function requireDevice(devices: DeviceItem[], preferred: string | null) {
  const address = selectAddress(devices, preferred);
  if (preferred && !devices.some(d => d.address === preferred)) {
    throw new Error(`首选设备 ${preferred} 离线，请恢复 ADB 连接后重试`);
  }
  if (!devices.length) throw new Error("未检测到设备，请检查 ADB 连接");
  if (!address) throw new Error("请在设置中选择要连接的设备");
  return address;
}

// Read the latest committed settings when the queued operation actually starts.
export class SettingsQueue {
  private tail = Promise.resolve();
  enqueue(write: () => Promise<void>) {
    const result = this.tail.then(write);
    this.tail = result.catch(() => {});
    return result;
  }
  idle() { return this.tail; }
}

export type SettingsPatch = Partial<Omit<Settings, "lootFilter">> & { lootFilter?: Partial<Settings["lootFilter"]> };

export function mergeSettings(current: Settings, patch: SettingsPatch): Settings {
  return { ...current, ...patch, lootFilter: { ...current.lootFilter, ...patch.lootFilter } };
}
