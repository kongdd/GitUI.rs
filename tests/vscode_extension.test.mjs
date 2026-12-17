import assert from "node:assert/strict";
import childProcess from "node:child_process";
import { EventEmitter } from "node:events";
import test from "node:test";

import extension from "../vscode/dist/extension.js";

const { launchCommand, openProject } = extension;

function folder(name, scheme = "file") {
  return { name, uri: { scheme, fsPath: `/workspace/${name}` } };
}

function remoteFolder(authority, path) {
  return { name: "repo", uri: { scheme: "vscode-remote", authority, path } };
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
  assert.deepEqual(launchCommand(mac, "darwin"), [
    "/usr/bin/open", ["-b", "io.github.kongdd.gitui", "--", mac],
  ]);
  assert.deepEqual(launchCommand(windows, "win32"), ["gitui.exe", [windows]]);
  const ssh = "ssh://server/srv/app";
  assert.deepEqual(launchCommand(ssh, "darwin"), ["/Applications/GitUI.app/Contents/MacOS/gitui", [ssh]]);
  assert.deepEqual(launchCommand(ssh, "win32"), ["gitui.exe", [ssh]]);
  assert.throws(() => launchCommand(mac, "linux"), /macOS and Windows/);
});

test("Windows waits for launch, not GUI exit, and reports spawn errors", async (t) => {
  const child = Object.assign(new EventEmitter(), { unref: t.mock.fn() });
  const spawn = t.mock.method(childProcess, "spawn", () => child);
  const target = "C:\\my repo";
  const launched = extension.launchGitUI(target, "win32");
  assert.deepEqual(spawn.mock.calls[0].arguments, [
    "gitui.exe", [target], { detached: true, stdio: "ignore" },
  ]);
  child.emit("spawn");
  await launched;
  assert.equal(child.unref.mock.callCount(), 1);

  const failed = extension.launchGitUI(target, "win32");
  child.emit("error", new Error("ENOENT"));
  await assert.rejects(failed, /ENOENT/);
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

test("opens an SSH workspace with its original alias and encoded path", async () => {
  const active = remoteFolder("ssh-remote+devbox", "/srv/项目 #?%20");
  const api = editor([remoteFolder("ssh-remote+devbox", "/srv/first"), active], { active, remoteName: "ssh-remote" });
  await openProject(api, api.launch);
  assert.deepEqual(api.calls, [["launch", "ssh://devbox/srv/%E9%A1%B9%E7%9B%AE%20%23%3F%2520"]]);
});

test("preserves SSH username, port and IPv6 from a structured VS Code authority", async () => {
  const authority = Buffer.from(JSON.stringify({ hostName: "fd00::1", user: "dev", port: 2222 })).toString("hex");
  const api = editor([remoteFolder(`ssh-remote+${authority}`, "/~/repo")], { remoteName: "ssh-remote" });
  await openProject(api, api.launch);
  assert.deepEqual(api.calls, [["launch", "ssh://dev@[fd00::1]:2222/./~/repo"]]);
});

test("accepts plain SSH authorities with a username, port or IPv6 address", async () => {
  for (const [authority, target] of [
    ["dev@box:2222", "ssh://dev@box:2222/srv/repo"],
    ["[::1]:2222", "ssh://[::1]:2222/srv/repo"],
    ["dev@fd00::1", "ssh://dev@[fd00::1]/srv/repo"],
  ]) {
    const api = editor([remoteFolder(`ssh-remote+${authority}`, "/srv/repo")], { remoteName: "ssh-remote" });
    await openProject(api, api.launch);
    assert.deepEqual(api.calls, [["launch", target]], authority);
  }
});

test("reports invalid SSH authorities without launching GitUI", async () => {
  for (const authority of ["devbox/other", "box:65536", "[box]:2222", "@box", "[fe80::1%en0]"]) {
    const api = editor([remoteFolder(`ssh-remote+${authority}`, "/srv/repo")], { remoteName: "ssh-remote" });
    await openProject(api, api.launch);
    assert.deepEqual(api.calls, [["error", "GitUI could not open the project: Invalid Remote - SSH address."]], authority);
  }
});

test("does not open a canceled, missing, non-SSH remote or virtual project", async () => {
  const canceled = editor([folder("first"), folder("second")]);
  const empty = editor(undefined);
  const remote = editor([remoteFolder("wsl+debian", "/srv/repo")], { remoteName: "wsl" });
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
