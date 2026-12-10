// Match the Changes panel, including a terminal shown outside the active space.
export function location(space, focus, panes) {
  const pane = panes.find(p => p.pane === focus?.pane);
  const terminal = focus?.terminal;
  const on = focus?.pane === null && terminal
    ? (terminal.includes("/") ? terminal.split("/")[0] : null)
    : space?.machine ?? null;
  return { on, cwd: pane?.cwd || focus?.cwd || space?.folder };
}

function output(result) {
  if (result.code !== 0) throw new Error(result.stderr.trim() || "Command failed");
  return result.stdout;
}

export async function openRepository({ cwd, on }, exec, hc, launcher = "gitui-launcher") {
  if (!cwd) throw new Error("No repository folder selected");
  const root = output(await exec("git", ["rev-parse", "--show-toplevel"], { on, cwd }))
    .replace(/\r?\n$/, "");
  let target = root;
  if (on) {
    const { machines } = JSON.parse(output(await hc(["machine", "ls", "--json"])));
    const machine = machines.find(m => m.name === on);
    if (!machine?.target || machine.via) throw new Error(`No SSH target for ${on}`);
    if (!root.startsWith("/")) throw new Error("SSH requires an absolute Unix path");
    target = "ssh://" + machine.target + root.split("/").map(encodeURIComponent).join("/");
  }
  // GitUI is a desktop app: launch it locally, even for a remote worktree.
  output(await exec(launcher, [target]));
}
