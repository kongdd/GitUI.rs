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
  render() {
    const t = theme();
    if (props()?.hcAddress) return copyAddress(t, props());
    return h_flex().size_full().items_center().px(8).child(
      div().id("open-gitui").rounded(5).px(8).py(3).text_size(12)
        .text_color(t.foreground).bg(t.raised).cursor_pointer().hover(s => s.bg(t.hover))
        .child(this.busy ? "Opening…" : "Open in GitUI")
        .on_click((_, cx) => {
          if (this.busy) return;
          const repo = location(spaces().find(s => s.active), focused(), panes());
          this.busy = true;
          cx.notify();
          cx.spawn(async cx => {
            try {
              await openRepository(repo, exec, hc, props()?.gitui);
            } catch (e) {
              notify({ title: "GitUI", body: String(e.message || e), level: "error" });
            } finally {
              this.busy = false;
              cx.notify();
            }
          });
        })
    );
  }
}
