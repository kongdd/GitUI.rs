import assert from "node:assert/strict";
import test from "node:test";
import { location, openRepository } from "../herdr/repository.js";

const ok = stdout => ({ code: 0, stdout, stderr: "" });
const cwd = "/work/nested";

for (const [label, on, root, target] of [
  ["local", null, "/work/repo %", "/work/repo %"],
  ["SSH", "build", "/代码/a #b/%20", "ssh://me@host:2222/%E4%BB%A3%E7%A0%81/a%20%23b/%2520"],
]) {
  test(label + " opens the worktree root using the local launcher", async () => {
    const calls = [];
    const exec = async (...args) => {
      calls.push(args);
      return ok(args[0] === "git" ? root + "\n" : "");
    };
    const hc = async args => {
      assert.ok(on);
      assert.deepEqual(args, ["machine", "ls", "--json"]);
      return ok(JSON.stringify({ machines: [{ name: "build", target: "me@host:2222" }] }));
    };
    await openRepository({ cwd, on }, exec, hc);
    assert.deepEqual(calls, [
      ["git", ["rev-parse", "--show-toplevel"], { on, cwd }],
      ["gitui-launcher", [target]],
    ]);
  });
}

test("Windows launcher and worktree paths are passed unchanged", async () => {
  const launcher = "C:\\User Apps\\GitUI\\gitui-launcher.exe";
  const root = "C:/用户/My Repo #1";
  const calls = [];
  await openRepository({ cwd, on: null }, async (...args) => {
    calls.push(args);
    return ok(root + "\r\n");
  }, undefined, launcher);
  assert.deepEqual(calls[1], [launcher, [root]]);
});

test("folder follows the focused pane or detached terminal", () => {
  const space = { machine: "amd", folder: "/start" };
  assert.deepEqual(location(space, { pane: "p1" }, [{ pane: "p1", cwd }]), { cwd, on: "amd" });
  assert.deepEqual(location(space, { pane: null, terminal: "other/t1", cwd }, []), { cwd, on: "other" });
  assert.deepEqual(location(space, { pane: null, terminal: "t1", cwd }, []), { cwd, on: null });
});

test("git errors and non-SSH machines never reach the launcher", async () => {
  const repo = { cwd, on: "box" };
  const fail = async () => assert.fail("unexpected command");
  await assert.rejects(openRepository(repo, async cmd => {
    assert.equal(cmd, "git");
    return { code: 128, stderr: "not a git repository" };
  }, fail), /not a git repository/);
  for (const machines of [[], [{ name: "box", target: "box", via: true }]]) {
    await assert.rejects(openRepository(repo, async cmd => {
      assert.equal(cmd, "git");
      return ok("/srv/repo\n");
    }, async () => ok(JSON.stringify({ machines }))), /No SSH target/);
  }
});
