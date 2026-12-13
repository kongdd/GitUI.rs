import * as si from "systeminformation";
import type { WorkspaceConfiguration } from "vscode";

type Disk = Awaited<ReturnType<typeof si.fsSize>>[number];

const frequencies = { GHz: 1, MHz: 1e3, KHz: 1e6, Hz: 1e9 };
const memoryUnits = { GB: 1024 ** 3, MB: 1024 ** 2, KB: 1024, B: 1 };

function bytes(value: number, precision: number) {
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  let i = 0;
  while (value >= 1024 && i < units.length - 1) {
    value /= 1024;
    i++;
  }
  return `${value.toFixed(precision)} ${units[i]}`;
}

function diskSpace(disk: Disk, format: string, precision: number) {
  switch (format) {
    case "PercentUsed":
      return `${disk.use.toFixed(precision)}% used`;
    case "Remaining":
      return `${bytes(disk.available, precision)} remaining`;
    case "UsedOutOfTotal":
      return `${bytes(disk.used, precision)}/${bytes(disk.size, precision)} used`;
    default:
      return `${(100 - disk.use).toFixed(precision)}% remaining`;
  }
}

export function resourceSampler(config: WorkspaceConfiguration, system = si) {
  if (!config.get("enabled")) return;

  const precision = Math.max(0, Math.min(2, config.get<number>("show.precision", 1)));
  const freqUnit = config.get<keyof typeof frequencies>("freq.unit", "GHz");
  const memUnit = config.get<keyof typeof memoryUnits>("mem.unit", "GB");
  const freq = Object.hasOwn(frequencies, freqUnit) ? freqUnit : "GHz";
  const mem = Object.hasOwn(memoryUnits, memUnit) ? memUnit : "GB";
  const drives = config.get<string[]>("disk.drives", []);
  const format = config.get<string>("disk.format", "PercentRemaining");
  const readers = {
    async cpuusage() {
      const { currentLoad } = await system.cpuCurrentLoad();
      return `$(pulse) ${currentLoad.toFixed(precision)}%`;
    },
    async cpufreq() {
      const { avg } = await system.cpuCurrentSpeed();
      return avg > 0 ? `$(dashboard) ${(avg * frequencies[freq]).toFixed(precision)} ${freq}` : "";
    },
    async mem() {
      const { active, total } = await system.mem();
      const amount = (value: number) => (value / memoryUnits[mem]).toFixed(precision);
      return `$(server) ${amount(active)}/${amount(total)} ${mem}`;
    },
    async battery() {
      const batteries = await system.battery();
      return batteries
        .flatMap(({ percent }) => percent == null ? [] : [`$(plug) ${Math.max(0, Math.min(100, percent))}%`])
        .join("  ");
    },
    async disk() {
      const disks = await system.fsSize();
      return disks
        .filter(disk => disk.size > 0 && Number.isFinite(disk.use))
        .filter(disk => !drives.length || drives.includes(disk.fs) || drives.includes(disk.mount))
        .map(disk => `$(database) ${disk.fs} ${diskSpace(disk, format, precision)}`)
        .join("  ");
    },
    async cputemp() {
      const { main } = await system.cpuTemperature();
      return main != null && main >= 0 ? `$(flame) ${main.toFixed(precision)} °C` : "";
    },
  };

  const enabled = Object.entries(readers).filter(([key]) => config.get(`show.${key}`));
  if (!enabled.length) return;

  return async () => {
    const values = await Promise.all(enabled.map(([, read]) => read().catch(() => "")));
    return values.filter(Boolean).join("  ");
  };
}
