use super::chrome::{TOOLBAR_HEIGHT, compact_button};
use super::{BORDER, MUTED, Workspace, column, row};
use crate::workspace::{Command, ErrorPanel, Failure, errors::ErrorBanner};
use gpui::{Context, Div, Window, div, prelude::*, px, relative, rgb};
use gpui_component::button::ButtonVariants;

impl Workspace {
    pub(super) fn error_banners<'a>(
        &'a self,
        cx: &'a Context<Self>,
    ) -> impl Iterator<Item = Div> + 'a {
        ErrorBanner::ALL.into_iter().filter_map(move |banner| {
            let message = self.error_message(banner)?;
            Some(
                row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .bg(rgb(0xfae6e8))
                    .child(div().flex_1().min_w_0().child(message.to_owned()))
                    .child(
                        compact_button(("dismiss-error", banner as usize), "Dismiss error", true)
                            .ghost()
                            .flex_shrink_0()
                            .child("×")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dismiss_error_banner(banner, cx);
                            })),
                    ),
            )
        })
    }

    pub(super) fn error_overlay(&self, window: &Window, cx: &Context<Self>) -> Option<Div> {
        let panel = self.error_panel?;
        let failures = &self.tab()?.failures;
        let height = window.viewport_size().height * 0.55;
        let content = match panel {
            ErrorPanel::Live => div()
                .id("live-error")
                .overflow_y_scroll()
                .max_h(height)
                .w_full()
                .px_3()
                .py_2()
                .bg(rgb(0xffdf83))
                .border_t_4()
                .border_color(rgb(0xe78a16))
                .child(failures.front()?.output.clone())
                .into_any_element(),
            ErrorPanel::History(selected) => row()
                .items_stretch()
                .w_full()
                .h(height.min(px(300.)))
                .bg(rgb(0xffffff))
                .border_1()
                .border_color(rgb(BORDER))
                .child(
                    column()
                        .id("error-list")
                        .w(relative(0.5))
                        .overflow_y_scroll()
                        .bg(rgb(0xebedee))
                        .children(failures.iter().enumerate().map(|(index, failure)| {
                            self.error_item(index, failure, selected == index, cx)
                        })),
                )
                .child(
                    div()
                        .id(("error-output", selected))
                        .flex_1()
                        .min_w_0()
                        .overflow_scroll()
                        .p_2()
                        .font_family("Menlo")
                        .whitespace_nowrap()
                        .child(failures.get(selected)?.output.clone()),
                )
                .into_any_element(),
        };
        Some(
            row().absolute().top(px(TOOLBAR_HEIGHT)).left_1().right_1().justify_center().child(
                div()
                    .id("error-panel")
                    .track_focus(&self.error_focus)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.error_focus.focus(window, cx);
                    }))
                    .w_full()
                    .max_w(px(if panel == ErrorPanel::Live { 590. } else { 1120. }))
                    .occlude()
                    .text_size(px(13.))
                    .child(content),
            ),
        )
    }

    fn error_item(
        &self,
        index: usize,
        failure: &Failure,
        selected: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        row()
            .id(("failure", index))
            .px_2()
            .py_1()
            .gap_2()
            .flex_shrink_0()
            .cursor_pointer()
            .when(selected, |row| row.bg(rgb(0xd1dfef)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show_error_panel(Some(ErrorPanel::History(index)), window, cx)
            }))
            .child(
                column()
                    .items_end()
                    .italic()
                    .text_color(rgb(MUTED))
                    .child("Command")
                    .child("Status")
                    .child("Date"),
            )
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(failure.command.label())
                    .child(div().text_color(rgb(0xb76c08)).child("Failed"))
                    .child(failure.date.format("%H:%M").to_string()),
            )
            .when_some(
                match &failure.command {
                    Command::Sync(action, targets) => Some((*action, targets)),
                    _ => None,
                },
                |row, (action, targets)| {
                    row.child(
                        compact_button(
                            "retry",
                            "Retry command",
                            self.sync_available()
                                && self.tree().is_some_and(|tree| tree.catalog.sync == *targets),
                        )
                        .child("↻")
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.sync(action, window, cx);
                            },
                        )),
                    )
                },
            )
    }
}
