import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import test from "node:test";

// Run the installed handler and popup together without a Herdr window or system clipboard.
const mocks = {
  herdr: `
    export let popup, closed;
    export const openOverlay = value => { popup = value; };
    export const closeOverlay = id => { closed = id; popup = undefined; };
    export const props = () => ({ ...popup.props, overlay: 17 });
    export const theme = () => ({});
    export const focused = () => ({ agent: "t1" });
    export let exec, hc, notify, panes, spaces;`,
  "gpui-kit": `
    export class View {}
    export function div() {
      const node = {};
      const el = new Proxy(node, { get: (obj, key) => obj[key] ?? (value => {
        obj[key] = value; return el;
      }) });
      return el;
    }`,
  "gpui-base": `export { div as h_flex } from "gpui-kit";`,
};
registerHooks({
  resolve(name, context, next) {
    if (!Object.hasOwn(mocks, name)) return next(name, context);
    return { shortCircuit: true, url: `data:text/javascript,${encodeURIComponent(mocks[name])}` };
  },
});
const { addressMenu } = await import("../herdr/address.js");
const { default: GitUI } = await import("../herdr/main.js");
const host = await import("herdr");

for (const address of ["t7", "build/t1b"]) {
  test(`Copy Address uses the clicked row ${address}, not the focused terminal`, () => {
    let copied;
    addressMenu(address)(null, { stop_propagation() {} });
    assert.equal(host.popup.mod, "gitui");
    const item = new GitUI().render().child;
    assert.equal(item.child, "Copy Address");
    item.on_click(null, { write_to_clipboard: text => { copied = text; } });
    assert.equal(copied, address);
    assert.equal(host.closed, 17);
    assert.equal(host.popup, undefined);
  });
}

test("rows without an HC address do not open a popup", () => {
  for (const address of [undefined, ""]) addressMenu(address)(null, {});
  assert.equal(host.popup, undefined);
});
