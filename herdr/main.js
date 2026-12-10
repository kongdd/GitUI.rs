import { View, div } from "gpui-kit";
import { h_flex } from "gpui-base";
import { exec, focused, hc, notify, panes, props, spaces, theme } from "herdr";
import { location, openRepository } from "./repository.js";

export default class GitUI extends View {
  render() {
    const t = theme();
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
