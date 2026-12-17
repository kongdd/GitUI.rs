import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { promisify } from "node:util";
import type * as vscode from "vscode";

import { monitorResources } from "./monitor";
import { sshTarget } from "./ssh";

type VSCode = typeof vscode;

const run = promisify(execFile);
const macCli = "/Applications/GitUI.app/Contents/MacOS/gitui";

export function launchCommand(target: string, platform: NodeJS.Platform): [string, string[]] {
  switch (platform) {
    case "darwin":
      if (target.startsWith("ssh://")) return [macCli, [target]];
      return ["/usr/bin/open", ["-b", "io.github.kongdd.gitui", "--", target]];
    case "win32":
      return ["gitui.exe", [target]];
    default:
      throw new Error("GitUI is available on macOS and Windows.");
  }
}

async function selectFolder(window: VSCode["window"], workspace: VSCode["workspace"]) {
  const folders = workspace.workspaceFolders ?? [];
  if (folders.length === 0) {
    await window.showInformationMessage("Open a workspace folder before launching GitUI.");
    return;
  }

  const uri = window.activeTextEditor?.document.uri;
  const active = uri ? workspace.getWorkspaceFolder(uri) : undefined;
  if (active) return active;
  if (folders.length === 1) return folders[0];

  return window.showWorkspaceFolderPick({ placeHolder: "Select a project to open in GitUI" });
}

function projectTarget(uri: vscode.Uri, remoteName: string | undefined) {
  if (!remoteName && uri.scheme === "file") return uri.fsPath;
  if (remoteName === "ssh-remote" && uri.scheme === "vscode-remote") {
    return sshTarget(uri.authority, uri.path);
  }
}

export async function launchGitUI(target: string, platform = process.platform) {
  const [file, args] = launchCommand(target, platform);
  if (platform !== "win32") return run(file, args);

  // The first Windows process owns the GUI until the user closes it.
  const child = spawn(file, args, { detached: true, stdio: "ignore" });
  await once(child, "spawn");
  child.unref();
}

export async function openProject(
  { env, window, workspace }: Pick<VSCode, "env" | "window" | "workspace">,
  launch: (target: string) => Promise<unknown> = launchGitUI,
) {
  const folder = await selectFolder(window, workspace);
  if (!folder) return;

  try {
    const target = projectTarget(folder.uri, env.remoteName);
    if (!target) {
      await window.showWarningMessage("GitUI supports local and Remote - SSH workspaces.");
      return;
    }
    await launch(target);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    await window.showErrorMessage(`GitUI could not open the project: ${message}`);
  }
}

export function projectButtons(platform: NodeJS.Platform, remoteName?: string) {
  if (remoteName && remoteName !== "ssh-remote") return [];
  const buttons = [];
  if (platform === "darwin" || platform === "win32") {
    buttons.push(["gitui.openProject", "gitui-logo", "Open Project in GitUI"]);
  }
  if (!remoteName) {
    const explorer = platform === "darwin" ? "Finder" : "File Explorer";
    buttons.push(["gitui.openExplorer", "folder-opened", `Open Project Folder in ${explorer}`]);
  }
  if (platform === "darwin") {
    buttons.push(["gitui.focusHerdr", "gitui-herdr", "Focus Project in Herdr"]);
  }
  return buttons;
}

function projectToolbar(api: VSCode, context: vscode.ExtensionContext) {
  const { env, workspace, window, StatusBarAlignment } = api;
  const buttons = projectButtons(process.platform, env.remoteName);
  const items = buttons.map(([command, icon, name], index) => {
    const item = window.createStatusBarItem(command, StatusBarAlignment.Left, 99 - index);
    item.command = command;
    item.text = `$(${icon})`;
    item.tooltip = item.name = name;
    return item;
  });
  function refresh() {
    const scheme = env.remoteName ? "vscode-remote" : "file";
    const visible = workspace.workspaceFolders?.some(folder => folder.uri.scheme === scheme);
    for (const item of items) visible ? item.show() : item.hide();
  }
  context.subscriptions.push(...items, workspace.onDidChangeWorkspaceFolders(refresh));
  refresh();
}

export function activate(context: vscode.ExtensionContext, api: VSCode = require("vscode")) {
  const { commands, env, Uri } = api;
  context.subscriptions.push(
    commands.registerCommand("gitui.openProject", () => openProject(api)),
    commands.registerCommand("gitui.openExplorer", () => {
      if (env.remoteName) return;
      return openProject(api, async path => {
        if (!await env.openExternal(Uri.file(path))) throw new Error("Cannot open the project folder.");
      });
    }),
    commands.registerCommand("gitui.focusHerdr", () => {
      if (process.platform === "darwin") {
        return openProject(api, target => run(macCli, ["--focus-herdr", target]));
      }
    }),
    monitorResources(api),
  );
  projectToolbar(api, context);
}
