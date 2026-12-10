import assert from "node:assert/strict";
import test from "node:test";

import extension from "../vscode/dist/extension.js";

const { launchCommand, openProject } = extension;

function folder(name, scheme = "file") {
  return { name, uri: { scheme, fsPath: `/workspace/${name}` } };
}

function editor(folders, { active, remoteName, choose } = {}) {
  const calls = [];
  return {
    env: { remoteName },
    window: {
      activeTextEditor: active ? { document: { uri: active.uri } } : undefined,
      async showWorkspaceFolderPick() {
        calls.push(["pick"]);
        return folders[choose];
      },
      showErrorMessage: (message) => calls.push(["error", message]),
      showInformationMessage: () => calls.push(["info"]),
      showWarningMessage: () => calls.push(["warning"]),
    },
    workspace: {
      workspaceFolders: folders,
      getWorkspaceFolder: (uri) => folders.find((candidate) => candidate.uri === uri),
    },
    launch: async (directory) => calls.push(["launch", directory]),
    calls,
  };
}

test("passes the directory as one argument to the platform launcher", () => {
  const mac = "/workspace/项目 & repo";
  const windows = "C:\\workspace\\项目 & repo";
  assert.deepEqual(launchCommand(mac, "darwin"), ["/usr/bin/open", ["-b", "io.github.kongdd.gitui", "--", mac]]);
  assert.deepEqual(launchCommand(windows, "win32"), ["gitui-launcher.exe", [windows]]);
  assert.throws(() => launchCommand(mac, "linux"), /macOS and Windows/);
});

test("opens the only folder without an active editor", async () => {
  const api = editor([folder("repo")]);
  await openProject(api, api.launch);
  assert.deepEqual(api.calls, [["launch", "/workspace/repo"]]);
});

test("opens the folder containing the active file in a multi-root workspace", async () => {
  const active = folder("second");
  const api = editor([folder("first"), active], { active });
  await openProject(api, api.launch);
  assert.deepEqual(api.calls, [["launch", "/workspace/second"]]);
});

test("asks which folder to open when the active file is outside the workspace", async () => {
  const api = editor([folder("first"), folder("second")], { active: folder("outside"), choose: 1 });
  await openProject(api, api.launch);
  assert.deepEqual(api.calls, [["pick"], ["launch", "/workspace/second"]]);
});

test("does not open a canceled, missing, remote or virtual project", async () => {
  const canceled = editor([folder("first"), folder("second")]);
  const empty = editor(undefined);
  const remote = editor([folder("first"), folder("second")], { remoteName: "ssh-remote" });
  const virtual = editor([folder("virtual", "github")]);
  for (const [api, expected] of [
    [canceled, [["pick"]]],
    [empty, [["info"]]],
    [remote, [["warning"]]],
    [virtual, [["warning"]]],
  ]) {
    await openProject(api, api.launch);
    assert.deepEqual(api.calls, expected);
  }
});

test("reports launcher failures", async () => {
  const api = editor([folder("repo")]);
  await openProject(api, async () => { throw new Error("not installed"); });
  assert.deepEqual(api.calls, [["error", "GitUI could not open the project: not installed"]]);
});
