use gitui_rs::git::SyncAction;
use gpui::{
    Anchor, App, Context, Div, Entity, FocusHandle, IntoElement, KeyBinding, RenderOnce, Role,
    Stateful, WeakEntity, Window, actions, div, prelude::*, px,
};
use gpui_component::{
    ActiveTheme,
    button::Button,
    popover::{Popover, PopoverState},
    v_flex,
};

use super::Workspace;

actions!(push_menu, [Previous, Next, Submit]);
const CONTEXT: &str = "PushMenu";
const OPTIONS: [(SyncAction, &str); 4] = [
    (SyncAction::Push, "push"),
    (SyncAction::ForcePush, "push --force"),
    (SyncAction::ForcePushWithLease, "push --force-with-lease"),
    (SyncAction::PushNoVerify, "push --no-verify"),
];

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", Previous, Some(CONTEXT)),
        KeyBinding::new("down", Next, Some(CONTEXT)),
        KeyBinding::new("enter", Submit, Some(CONTEXT)),
    ]);
}

#[derive(IntoElement)]
pub(super) struct PushMenu(pub Button, pub WeakEntity<Workspace>);

struct Selection {
    index: usize,
    focus: FocusHandle,
}

impl RenderOnce for PushMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let selection = window.use_keyed_state("push-selection", cx, |_, cx| Selection {
            index: 0,
            focus: cx.focus_handle(),
        });
        let focus = selection.read(cx).focus.clone();
        let reset = selection.clone();
        Popover::new("push-menu")
            .anchor(Anchor::TopRight)
            .p_1()
            .trigger(self.0)
            .track_focus(&focus)
            .on_open_change(move |open, _, cx| {
                if *open {
                    select(&reset, 0, cx);
                }
            })
            .content(move |_, _, cx| choices(&self.1, &selection, cx))
    }
}

fn select(selection: &Entity<Selection>, index: usize, cx: &mut App) {
    selection.update(cx, |selection, cx| {
        if selection.index != index {
            selection.index = index;
            cx.notify();
        }
    });
}

fn choices(
    workspace: &WeakEntity<Workspace>,
    selection: &Entity<Selection>,
    cx: &Context<PopoverState>,
) -> Stateful<Div> {
    let run = submit(workspace, cx);
    v_flex()
        .id("push-choices")
        .role(Role::Menu)
        .aria_label("push options")
        .track_focus(&selection.read(cx).focus)
        .key_context(CONTEXT)
        .min_w(px(196.))
        .gap_0p5()
        .on_action({
            let selection = selection.clone();
            move |_: &Previous, _, cx| {
                let previous = (selection.read(cx).index + OPTIONS.len() - 1) % OPTIONS.len();
                select(&selection, previous, cx);
            }
        })
        .on_action({
            let selection = selection.clone();
            move |_: &Next, _, cx| {
                let next = (selection.read(cx).index + 1) % OPTIONS.len();
                select(&selection, next, cx);
            }
        })
        .on_action({
            let selection = selection.clone();
            let run = run.clone();
            move |_: &Submit, window, cx| run(OPTIONS[selection.read(cx).index].0, window, cx)
        })
        .children((0..OPTIONS.len()).map(|row| choice(row, selection.clone(), run.clone(), cx)))
}

fn choice(
    row: usize,
    selection: Entity<Selection>,
    run: impl Fn(SyncAction, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let (action, label) = OPTIONS[row];
    let selected = selection.read(cx).index == row;
    div()
        .id(label)
        .role(Role::MenuItem)
        .aria_label(label)
        .aria_selected(selected)
        .flex()
        .items_center()
        .h(px(26.))
        .px_2()
        .text_sm()
        .rounded(px(5.))
        .when(selected, |item| item.bg(cx.theme().accent).text_color(cx.theme().accent_foreground))
        .on_hover(move |hovered, _, cx| {
            if *hovered {
                select(&selection, row, cx);
            }
        })
        .on_click(move |_, window, cx| run(action, window, cx))
        .child(label)
}

fn submit(
    workspace: &WeakEntity<Workspace>,
    cx: &Context<PopoverState>,
) -> impl Fn(SyncAction, &mut Window, &mut App) + Clone + use<> {
    let workspace = workspace.clone();
    let popover = cx.weak_entity();
    move |action, window, cx| {
        let _ = popover.update(cx, |state, cx| state.dismiss(window, cx));
        let workspace = workspace.clone();
        window.defer(cx, move |window, cx| {
            let _ = workspace.update(cx, |workspace, cx| workspace.sync(action, window, cx));
        });
    }
}
