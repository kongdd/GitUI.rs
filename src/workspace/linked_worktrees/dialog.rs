use std::{cell::Cell, path::PathBuf};

use gitui_rs::git::{Repository, WorktreeCheckout};
use gpui::{
    AppContext, Context, Entity, Focusable, PathPromptOptions, SharedString, WeakEntity, Window,
    div, prelude::*, px,
};
use gpui_component::{
    Disableable, IndexPath, WindowExt,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
    radio::RadioGroup,
    select::{SearchableVec, Select, SelectState},
};

use super::Workspace;

impl Workspace {
    pub(in crate::workspace) fn show_add_worktree(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tree) = self.tree().filter(|tree| self.can_manage_worktrees(&tree.repo)) else {
            return;
        };
        let Some(list) = &tree.catalog.worktrees else { return };
        let branches = tree
            .catalog
            .locations
            .iter()
            .filter(|group| group.title == "Branches")
            .flat_map(|group| &group.refs)
            .filter(|branch| list.branch_available(&branch.name))
            .map(|branch| branch.name.clone())
            .collect();
        AddDialog::open(tree.repo.clone(), branches, window, cx);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Existing,
    New,
    Detached,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Existing, Self::New, Self::Detached];

    fn label(self) -> &'static str {
        match self {
            Self::Existing => "Existing branch",
            Self::New => "New branch",
            Self::Detached => "Detached HEAD",
        }
    }
}

struct AddDialog {
    workspace: WeakEntity<Workspace>,
    repo: Repository,
    path: Entity<InputState>,
    chosen_path: Option<(SharedString, PathBuf)>,
    existing: Entity<SelectState<SearchableVec<String>>>,
    new_branch: Entity<InputState>,
    start: Entity<InputState>,
    mode: Mode,
}

impl AddDialog {
    fn open(
        repo: Repository,
        branches: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let workspace = cx.weak_entity();
        let body = cx.new(|cx: &mut Context<Self>| {
            let path = cx.new(|cx| InputState::new(window, cx).placeholder("Worktree path"));
            let new_branch =
                cx.new(|cx| InputState::new(window, cx).placeholder("New branch name"));
            let start = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Start point (branch or commit)")
                    .default_value("HEAD")
            });
            let first = (!branches.is_empty()).then(|| IndexPath::new(0));
            let existing = cx.new(|cx| {
                SelectState::new(SearchableVec::new(branches), first, window, cx).searchable(true)
            });
            for input in [&path, &new_branch, &start] {
                cx.observe(input, |_, _, cx| cx.notify()).detach();
                cx.subscribe_in(input, window, |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.submit(window, cx);
                    }
                })
                .detach();
            }
            cx.observe(&existing, |_, _, cx| cx.notify()).detach();
            Self {
                workspace,
                repo,
                path,
                chosen_path: None,
                existing,
                new_branch,
                start,
                mode: if first.is_some() { Mode::Existing } else { Mode::New },
            }
        });
        let focus = body.read(cx).path.read(cx).focus_handle(cx);
        let initial_focus = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                focus.focus(window, cx);
            }
            dialog.title("Add Worktree").w(px(500.)).child(body.clone())
        });
    }

    fn browse(&self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose an empty worktree directory".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = prompt.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update_in(cx, |this, window, cx| {
                    this.path.update(cx, |input, cx| {
                        input.set_value(path.to_string_lossy().into_owned(), window, cx)
                    });
                    this.chosen_path = Some((this.path.read(cx).value(), path));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn valid(&self, cx: &Context<Self>) -> bool {
        !self.path.read(cx).value().trim().is_empty()
            && match self.mode {
                Mode::Existing => self.existing.read(cx).selected_value().is_some(),
                Mode::New => {
                    !self.new_branch.read(cx).value().trim().is_empty()
                        && !self.start.read(cx).value().trim().is_empty()
                }
                Mode::Detached => !self.start.read(cx).value().trim().is_empty(),
            }
    }

    fn submit(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.valid(cx) {
            return;
        }
        let value = self.path.read(cx).value();
        let path = self
            .chosen_path
            .as_ref()
            .filter(|(display, _)| *display == value)
            .map_or_else(|| PathBuf::from(value.as_str()), |(_, path)| path.clone());
        let existing = self.existing.read(cx).selected_value().cloned();
        let branch = self.new_branch.read(cx).value();
        let start = self.start.read(cx).value();
        let (repo, mode) = (self.repo.clone(), self.mode);
        let _ = self.workspace.update(cx, |this, cx| {
            if !this.can_manage_worktrees(&repo) {
                return;
            }
            window.close_dialog(cx);
            this.run_command(
                "Add Worktree",
                window,
                cx,
                move || {
                    let checkout = match mode {
                        Mode::Existing => WorktreeCheckout::Existing(existing.as_deref().unwrap()),
                        Mode::New => {
                            WorktreeCheckout::New { branch: branch.trim(), start: start.trim() }
                        }
                        Mode::Detached => WorktreeCheckout::Detached(start.trim()),
                    };
                    let added = repo.add_worktree(&path, checkout)?;
                    Ok((added, repo.worktrees()))
                },
                |this, (added, list), window, cx| {
                    this.update_worktree_list(list);
                    let warning = added
                        .warning
                        .map(|error| {
                            format!("Worktree created, but Git reported an error: {error:#}")
                        })
                        .or_else(|| this.error.take());
                    this.open_added_worktree(added.path, warning, window, cx);
                },
            );
        });
    }
}

impl Render for AddDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.path).aria_label("Worktree path")),
                    )
                    .child(
                        Button::new("browse")
                            .label("Browse…")
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .child("Enter an absolute path or a path relative to this repository."),
            )
            .child(
                RadioGroup::horizontal("worktree-checkout")
                    .children(Mode::ALL.map(Mode::label))
                    .selected_index(Mode::ALL.iter().position(|mode| *mode == self.mode))
                    .on_change(cx.listener(|this, index, _, cx| {
                        this.mode = Mode::ALL[*index];
                        cx.notify();
                    })),
            )
            .when(self.mode == Mode::Existing, |body| {
                body.child(
                    Select::new(&self.existing)
                        .placeholder("No available local branches")
                        .accessibility_label("Local branch"),
                )
            })
            .when(self.mode == Mode::New, |body| {
                body.child(Input::new(&self.new_branch).aria_label("New branch name"))
            })
            .when(self.mode != Mode::Existing, |body| {
                body.child(Input::new(&self.start).aria_label("Start point"))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("add")
                            .primary()
                            .label("Add Worktree")
                            .disabled(!self.valid(cx))
                            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}
