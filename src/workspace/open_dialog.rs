use std::{cell::Cell, path::PathBuf, sync::Arc};

use anyhow::Result;
use gitui_rs::git::ssh::{SshClone, SshDirectory, SshLocation, SshVisit};
use gpui::{AppContext, Context, Entity, Focusable, WeakEntity, Window, div, prelude::*, px};
use gpui_component::{
    Disableable, WindowExt,
    button::{Button, ButtonVariants},
    input::{Input, InputEvent, InputState},
};

use super::Workspace;

struct OpenDialog {
    workspace: WeakEntity<Workspace>,
    address: Entity<InputState>,
    directory: Option<Arc<SshDirectory>>,
    busy: bool,
    error: Option<String>,
}

impl Workspace {
    pub(super) fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || window.has_active_dialog(cx) {
            return;
        }
        self.open_dialog(None, window, cx);
    }

    pub(super) fn confirm_ssh(
        &mut self,
        address: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_busy(cx);
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            "Connect to this SSH address?",
            Some(&format!("{address:?}")),
            &["Cancel", "Connect"],
            cx,
        );
        Self::finish_busy(window, cx, answer, move |this, answer, window, cx| {
            if answer.ok() == Some(1) {
                this.open_ssh(address, window, cx);
            }
        });
    }

    pub(super) fn open_ssh(&mut self, address: String, window: &Window, cx: &mut Context<Self>) {
        let source = address.clone();
        self.run(
            window,
            cx,
            move || visit_ssh(&source),
            move |this, visit, window, cx| match visit {
                SshVisit::Repository(repo, status) => {
                    this.open_resolved_ssh(repo, status, window, cx)
                }
                SshVisit::Directory(directory) => {
                    this.open_dialog(Some((address, directory)), window, cx);
                }
            },
        );
    }

    fn open_dialog(
        &mut self,
        start: Option<(String, SshDirectory)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace = cx.weak_entity();
        let (value, directory) = start.unzip();
        let address = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder("ssh://host:~");
            if let Some(value) = value {
                input.set_value(value, window, cx);
            }
            input
        });
        let focus = address.read(cx).focus_handle(cx);
        let body = cx.new(|cx: &mut Context<OpenDialog>| {
            cx.observe(&address, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(&address, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.connect(window, cx);
                }
            })
            .detach();
            OpenDialog {
                workspace,
                address,
                directory: directory.map(Arc::new),
                busy: false,
                error: None,
            }
        });
        let initial_focus = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                focus.focus(window, cx);
            }
            dialog.title("Open Repository").w(px(520.)).child(body.clone())
        });
    }
}

fn visit_ssh(address: &str) -> Result<SshVisit> {
    address.parse::<SshLocation>()?.visit()
}

impl OpenDialog {
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.address.read(cx).value();
        self.visit(window, cx, move || visit_ssh(address.trim()));
    }

    fn navigate(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(directory) = self.directory.clone() {
            self.visit(window, cx, move || directory.visit(&path));
        }
    }

    fn visit(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> Result<SshVisit> + Send + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(SshVisit::Directory(directory)) => {
                        this.directory = Some(Arc::new(directory))
                    }
                    Ok(SshVisit::Repository(repo, status)) => {
                        this.finish(window, cx, move |workspace, window, cx| {
                            workspace.open_resolved_ssh(repo, status, window, cx);
                        })
                    }
                    Err(error) => this.show_error(error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        open: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
    ) {
        let opened = self.workspace.update(cx, |workspace, cx| {
            if workspace.busy {
                return false;
            }
            window.close_dialog(cx);
            open(workspace, window, cx);
            true
        });
        if !matches!(opened, Ok(true)) {
            self.error = Some("The workspace is busy. Try again when it finishes.".into());
            cx.notify();
        }
    }

    fn show_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.error = Some(format!("{error:#}"));
        cx.notify();
    }

    fn directory_view(&self, directory: &SshDirectory, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = directory
            .path
            .parent()
            .map(|path| (path, "↑  Parent directory".into()))
            .into_iter()
            .chain(directory.children.iter().filter_map(|path| {
                Some((path.as_path(), path.file_name()?.to_string_lossy().into_owned()))
            }));
        div().flex().flex_col().gap_1().child(div().truncate().child(directory.label())).child(
            div().id("remote-directories").max_h(px(260.)).overflow_y_scroll().children(
                entries.enumerate().map(|(index, (path, label))| {
                    let path = path.to_owned();
                    Button::new(("directory", index))
                        .w_full()
                        .ghost()
                        .label(label)
                        .disabled(self.busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.navigate(path.clone(), window, cx)
                        }))
                }),
            ),
        )
    }
}

impl Render for OpenDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let address = self.address.read(cx).value();
        let address = address.trim();
        let can_clone = address.parse::<SshClone>().is_ok();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(Input::new(&self.address).aria_label("SSH address").disabled(self.busy))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("choose-local")
                            .label("Choose Local Folder…")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.finish(window, cx, Workspace::choose_local);
                            })),
                    )
                    .child(
                        Button::new("open-ssh")
                            .primary()
                            .label(if self.busy { "Connecting…" } else { "Open SSH" })
                            .disabled(self.busy || address.is_empty())
                            .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx))),
                    )
                    .child(
                        Button::new("clone-ssh")
                            .label("Clone to Local…")
                            .disabled(self.busy || !can_clone)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let address = this.address.read(cx).value();
                                match address.trim().parse::<SshClone>() {
                                    Ok(source) => {
                                        this.finish(window, cx, move |workspace, window, cx| {
                                            workspace.choose_clone(source, window, cx);
                                        })
                                    }
                                    Err(error) => this.show_error(error, cx),
                                }
                            })),
                    ),
            )
            .when_some(self.error.clone(), |body, error| body.child(div().text_sm().child(error)))
            .when_some(self.directory.as_ref(), |body, directory| {
                body.child(self.directory_view(directory, cx))
            })
    }
}
