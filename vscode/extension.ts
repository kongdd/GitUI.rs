import { execFile } from "node:child_process";
import { promisify } from "node:util";
import type * as vscode from "vscode";

type VSCode = typeof vscode;

const run = promisify(execFile);

export function launchCommand(directory: string, platform: NodeJS.Platform): [string, string[]] {
  switch (platform) {
    case "darwin":
      return ["/usr/bin/open", ["-b", "io.github.kongdd.gitui", "--", directory]];
    case "win32":
      return ["gitui-launcher.exe", [directory]];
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

function launchGitUI(directory: string) {
  return run(...launchCommand(directory, process.platform));
}

export async function openProject(
  { env, window, workspace }: Pick<VSCode, "env" | "window" | "workspace">,
  launch: (directory: string) => Promise<unknown> = launchGitUI,
) {
  const folder = env.remoteName ? undefined : await selectFolder(window, workspace);
  if (env.remoteName || (folder && folder.uri.scheme !== "file")) {
    await window.showWarningMessage("GitUI can only open local workspace folders from VS Code.");
    return;
  }

  if (!folder) return;

  try {
    await launch(folder.uri.fsPath);
  } catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    await window.showErrorMessage(`GitUI could not open the project: ${message}`);
  }
}

export function activate(context: vscode.ExtensionContext) {
  const api: VSCode = require("vscode");
  context.subscriptions.push(api.commands.registerCommand("gitui.openProject", () => openProject(api)));
}
