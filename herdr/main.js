import { View, div } from "gpui-kit";
import { h_flex } from "gpui-base";
import { closeOverlay, exec, focused, hc, notify, panes, props, spaces, theme } from "herdr";
import { location, openRepository } from "./repository.js";

function copyAddress(t, { hcAddress, overlay }) {
  return div().w_full().p(5).bg(t.popover).text_size(12.8)
    .child(h_flex().id("copy-address").h(31).px(8).rounded(7).items_center()
      .text_color(t.foreground).cursor_pointer().hover(el => el.bg(t.hover))
      .on_click((_event, cx) => {
        cx.write_to_clipboard(hcAddress);
        closeOverlay(overlay);
      })
      .child("Copy Address"));
}

export default class GitUI extends View {
  open(launcher, cx) {
    if (this.busy) return;
    const repo = location(spaces().find(s => s.active), focused(), panes());
    this.busy = true;
    cx.notify();
    cx.spawn(async cx => {
      try {
        await openRepository(repo, exec, hc, launcher);
      } catch (e) {
        notify({ title: "GitUI", body: String(e.message || e), level: "error" });
      } finally {
        this.busy = false;
        cx.notify();
      }
    });
  }

  render() {
    const t = theme();
    const options = props();
    if (options?.hcAddress) return copyAddress(t, options);
    const bar = options?.toolbar;
    const sheet = bar === "sheet-tabs";
    const status = bar === "status";
    const height = status ? 22 : sheet ? 28 : 26;
    const label = bar ? "GitUI" : "Open in GitUI";
    const busy = bar ? "…" : "Opening…";
    const row = h_flex().size_full().items_center()
      .when(!bar, el => el.px(8))
      .when(status, el => el.bg(t.chrome).border_t(1).border_color(t.border))
      .when(bar === "tabs" || bar === "tabs-graph",
        el => el.bg(t.chrome).border_b(1).border_color(t.border))
      // Sheet's controls sit in a 35 px strip at the bottom of the title bar.
      .when(sheet, el => el.items_end());
    const button = h_flex().id("open-gitui").items_center().cursor_pointer()
      .h(height).px(sheet ? 9 : 8).rounded(sheet ? 7 : 6)
      .text_size(sheet ? 12.5 : 12).text_color(bar ? t.muted : t.foreground)
      .when(!bar, el => el.bg(t.raised))
      .hover(s => s.bg(t.hover).text_color(t.foreground))
      .accessibility_label("Open in GitUI").tooltip("Open in GitUI")
      .on_mouse_down("left", (_, cx) => cx.stop_propagation())
      .on_click((_, cx) => this.open(options?.gitui, cx))
      .child(this.busy ? busy : label);
    return row.child(sheet ? h_flex().h(35).items_center().child(button) : button);
  }
}
