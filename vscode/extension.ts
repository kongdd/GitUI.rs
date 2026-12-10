import { execFile } from "node:child_process";
import { promisify } from "node:util";
import type * as vscode from "vscode";

import { sshTarget } from "./ssh";

type VSCode = typeof vscode;

const run = promisify(execFile);

export function launchCommand(target: string, platform: NodeJS.Platform): [string, string[]] {
  switch (platform) {
    case "darwin":
      if (target.startsWith("ssh://")) {
        return ["/Applications/GitUI.app/Contents/MacOS/gitui-launcher", [target]];
      }
      return ["/usr/bin/open", ["-b", "io.github.kongdd.gitui", "--", target]];
    case "win32":
      return ["gitui-launcher.exe", [target]];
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

function launchGitUI(target: string) {
  return run(...launchCommand(target, process.platform));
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

export function activate(context: vscode.ExtensionContext) {
  const api: VSCode = require("vscode");
  context.subscriptions.push(api.commands.registerCommand("gitui.openProject", () => openProject(api)));
}
