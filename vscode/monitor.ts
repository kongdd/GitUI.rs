import type * as vscode from "vscode";
import { resourceSampler } from "./resources";

const section = "gitui.resmon";

function start({ workspace, window, StatusBarAlignment }: typeof vscode) {
  const config = workspace.getConfiguration(section);
  const sample = resourceSampler(config);
  if (!sample) return;

  const alignment = config.get("alignLeft") ? StatusBarAlignment.Left : StatusBarAlignment.Right;
  const item = window.createStatusBarItem(section, alignment);
  item.name = "GitUI: Local Resources";
  item.tooltip = "Local resources · Click to configure";
  item.command = { command: "workbench.action.openSettings", title: item.name, arguments: [section] };
  const color = config.get<string>("color", "");
  if (/^#[0-9a-f]{6}$/i.test(color)) item.color = color;

  const seconds = Number(config.get("updateFrequency", 5));
  const interval = Number.isFinite(seconds) ? Math.min(2 ** 31 - 1, Math.max(200, seconds * 1000)) : 5000;
  let timer: NodeJS.Timeout | undefined;
  let disposed = false;
  const update = async () => {
    const text = await sample();
    if (disposed) return;
    item.text = text;
    if (text) item.show();
    else item.hide();
    timer = setTimeout(update, interval);
  };
  void update();
  return {
    dispose() {
      disposed = true;
      clearTimeout(timer);
      item.dispose();
    },
  };
}

export function monitorResources(api: typeof vscode) {
  let monitor = start(api);
  const listener = api.workspace.onDidChangeConfiguration(event => {
    if (!event.affectsConfiguration(section)) return;
    monitor?.dispose();
    monitor = start(api);
  });
  return {
    dispose() {
      listener.dispose();
      monitor?.dispose();
    },
  };
}
