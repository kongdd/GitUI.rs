import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { setImmediate } from "node:timers/promises";

import { activate, projectButtons } from "../vscode/dist/extension.js";
import { resourceSampler } from "../vscode/dist/resources.js";

const manifest = JSON.parse(readFileSync(new URL("../vscode/package.json", import.meta.url)));
const settings = manifest.contributes.configuration.properties;

function config(overrides = {}) {
  return {
    get(key) {
      return overrides[key] ?? settings[`gitui.resmon.${key}`].default;
    },
  };
}

test("the status bar offers only supported project actions", () => {
  const commands = (...args) => projectButtons(...args).map(([id]) => id);
  const git = "gitui.openProject", files = "gitui.openExplorer", herdr = "gitui.focusHerdr";
  assert.deepEqual(commands("darwin"), [git, files, herdr]);
  assert.deepEqual(commands("darwin", "ssh-remote"), [git, herdr]);
  assert.deepEqual(commands("darwin", "dev-container"), []);
  assert.deepEqual(commands("win32"), [git, files]);
  assert.deepEqual(commands("win32", "ssh-remote"), [git]);
  assert.deepEqual(commands("linux"), [files]);
});

test("only enabled metrics are read; missing sensors and failed probes do not mask other metrics", async () => {
  const calls = [];
  const system = {
    cpuCurrentLoad: () => ({ currentLoad: 12.34 }),
    cpuCurrentSpeed: () => ({ avg: 2.25 }),
    mem: () => ({ active: 2 ** 30, total: 2 ** 33 }),
    battery: () => [{ percent: null }, { percent: 83 }, { percent: 102 }],
    fsSize: () => calls.push("disk"),
    cpuTemperature: () => calls.push("temp"),
  };
  const units = { "freq.unit": "MHz", "mem.unit": "MB", "show.precision": 0 };
  const text = await resourceSampler(config(units), system)();
  assert.equal(text, "$(pulse) 12%  $(dashboard) 2250 MHz  $(server) 1024/8192 MB  $(plug) 83%  $(plug) 100%");
  assert.deepEqual(calls, []);
  system.battery = () => [];
  system.cpuTemperature = () => ({ main: null });
  system.cpuCurrentSpeed = () => Promise.reject(new Error("unsupported"));
  const sample = resourceSampler(config({ "show.cputemp": true }), system);
  assert.equal(await sample(), "$(pulse) 12.3%  $(server) 1.0/8.0 GB");
  system.cpuTemperature = () => ({ main: 45 });
  assert.match(await sample(), /45\.0 °C$/);
  assert.equal(resourceSampler(config({ enabled: false }), system), undefined);
});

test("disk formats use reported available space and filter by device or mount point", async () => {
  const gb = 1024 ** 3;
  const disk = { fs: "/dev/a", mount: "/", size: 8 * gb, used: 3 * gb, available: gb, use: 75 };
  const system = { fsSize: () => [disk, { ...disk, fs: "/dev/b", mount: "/data" }] };
  const options = { "show.cpuusage": false, "show.cpufreq": false, "show.mem": false, "show.battery": false };
  assert.equal(resourceSampler(config(options), system), undefined);
  function sample(format, drive) {
    const cfg = config({ ...options, "show.disk": true, "disk.format": format, "disk.drives": [drive] });
    return resourceSampler(cfg, system)();
  }
  assert.equal(await sample("PercentRemaining", "/"), "$(database) /dev/a 25.0% remaining");
  assert.equal(await sample("PercentUsed", "/dev/a"), "$(database) /dev/a 75.0% used");
  assert.equal(await sample("Remaining", "/data"), "$(database) /dev/b 1.0 GB remaining");
  assert.equal(await sample("UsedOutOfTotal", "/"), "$(database) /dev/a 3.0 GB/8.0 GB used");
  assert.equal(await sample("Remaining", "/missing"), "");
});

test("Explorer opens the local project; reconfiguring the monitor leaves project buttons intact", async t => {
  const context = { subscriptions: [] };
  t.after(() => context.subscriptions.forEach(item => item.dispose()));
  const items = new Map(), commands = new Map(), opened = [];
  const settings = { enabled: false, "show.cpuusage": false, "show.cpufreq": false, "show.battery": false };
  let changeFolders, changeConfig;
  const disposable = { dispose() {} };
  const workspace = {
    workspaceFolders: [{ uri: { scheme: "file", fsPath: "/work/my repo" } }],
    onDidChangeWorkspaceFolders(fn) { changeFolders = fn; return disposable; },
    onDidChangeConfiguration(fn) { changeConfig = () => fn({ affectsConfiguration: () => true }); return disposable; },
    getConfiguration: () => config(settings),
  };
  activate(context, {
    workspace,
    StatusBarAlignment: { Left: 1, Right: 2 },
    Uri: { file: path => ({ path }) },
    env: { openExternal: uri => opened.push(uri.path) },
    commands: { registerCommand(id, fn) { commands.set(id, fn); return disposable; } },
    window: {
      createStatusBarItem(id, alignment) {
        const item = {
          alignment,
          show() { this.visible = true; },
          hide() { this.visible = false; },
          dispose() { this.disposed = true; },
        };
        items.set(id, item);
        return item;
      },
    },
  });
  const button = items.get("gitui.openExplorer");
  assert.ok(button.visible);
  await commands.get(button.command)();
  assert.deepEqual(opened, ["/work/my repo"]);
  assert.ok(!items.has("gitui.resmon"));
  Object.assign(settings, { enabled: true, alignLeft: false, color: "#112233" });
  changeConfig();
  const monitor = items.get("gitui.resmon");
  assert.equal(monitor.alignment, 2);
  assert.equal(monitor.color, "#112233");
  settings.enabled = false;
  changeConfig();
  await setImmediate();
  assert.ok(monitor.disposed && !monitor.visible);
  assert.ok(button.visible);
  workspace.workspaceFolders = [];
  changeFolders();
  assert.equal(button.visible, false);
});
