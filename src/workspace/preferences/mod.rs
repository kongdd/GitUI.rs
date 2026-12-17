mod ai;

use ai::AiPreferences;
use anyhow::{Context as _, Result};
use gitui_rs::{
    repository_app::{AppEdit, AppPlacement, RepositoryApp, RepositoryApps},
    settings::{CiScope, Settings, parse_file_row_height, parse_tree_indent},
};
use gpui::{
    App, Bounds, Context, Div, Entity, FocusHandle, Stateful, WeakEntity, Window, WindowBounds,
    WindowHandle, WindowOptions, div, prelude::*, px, size,
};
use gpui_component::{
    ActiveTheme, Disableable, Icon, IconName, Root, Sizable, TitleBar,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu, PopupMenu, PopupMenuItem},
    tooltip::Tooltip,
};

use super::Workspace;
use crate::CloseRepository;

impl Workspace {
    pub(super) fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.open_preferences(false, cx);
    }

    pub(super) fn open_preferences(&mut self, show_ai: bool, cx: &mut Context<Self>) {
        // Serialize requests so a second shortcut reuses the window still being opened.
        let previous = self.opening_preferences.take();
        self.opening_preferences = Some(cx.spawn(async move |workspace, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let Ok(handle) = workspace.read_with(cx, |this, _| this.preferences) else { return };
            if let Some(handle) = handle
                && handle
                    .update(cx, |root, window, cx| {
                        if show_ai && let Ok(view) = root.view().clone().downcast::<Preferences>() {
                            view.update(cx, |view, cx| view.select_tab(PreferencesTab::Ai, cx));
                        }
                        window.activate_window();
                    })
                    .is_ok()
            {
                return;
            }
            let tab = if show_ai {
                PreferencesTab::Ai
            } else if cfg!(windows) {
                PreferencesTab::History
            } else {
                PreferencesTab::Apps
            };
            let Ok(opening) = workspace.update(cx, |this, cx| {
                settings_window(workspace.clone(), this.settings.clone(), tab, cx)
            }) else {
                return;
            };
            let result = opening.await;
            let _ = workspace.update(cx, |this, cx| match result {
                Ok(handle) => this.preferences = Some(handle),
                Err(error) => {
                    this.error = Some(format!("Could not open Settings: {error:#}"));
                    cx.notify();
                }
            });
        }));
    }

    fn edit_apps(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut RepositoryApps) -> Result<bool>,
    ) -> Result<()> {
        let mut settings = self.settings.clone();
        if !edit(&mut settings.repository_apps)? {
            return Ok(());
        }
        self.store_preferences(settings, cx)?;
        let apps = &self.settings.repository_apps;
        self.app_icons.get_mut().retain(|id, _| apps.all().iter().any(|app| &app.bundle_id == id));
        Ok(())
    }

    pub(super) fn store_preferences(
        &mut self,
        settings: Settings,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        settings
            .save(self.settings_path.as_deref().context("No settings directory")?)
            .context("Could not save Settings")?;
        self.settings = settings;
        self.settings_dirty = false;
        cx.notify();
        Ok(())
    }
}

fn settings_window(
    workspace: WeakEntity<Workspace>,
    settings: Settings,
    tab: PreferencesTab,
    cx: &mut App,
) -> gpui::Task<Result<WindowHandle<Root>>> {
    let bounds = Bounds::centered(None, size(px(560.), px(480.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(420.), px(320.))),
            ..TitleBar::window_options()
        },
        move |window, cx| {
            window.set_window_title("Settings");
            let view = cx.new(|cx: &mut Context<Preferences>| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                let ssh_refresh = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(settings.ssh_refresh_seconds.to_string())
                });
                cx.subscribe_in(&ssh_refresh, window, |this, _, event, _, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.apply_ssh_refresh(cx);
                    }
                })
                .detach();
                let tree_indent = cx.new(|cx| {
                    InputState::new(window, cx).default_value(settings.file_tree_indent.to_string())
                });
                let row_height = cx.new(|cx| {
                    InputState::new(window, cx)
                        .default_value(settings.file_row_height().to_string())
                });
                for input in [&tree_indent, &row_height] {
                    cx.subscribe_in(input, window, |this, _, event, _, cx| {
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            this.apply_file_layout(cx);
                        }
                    })
                    .detach();
                }
                let ai = AiPreferences::new(settings.ai, window, cx);
                Preferences {
                    workspace,
                    focus,
                    ai,
                    ssh_refresh,
                    tree_indent,
                    row_height,
                    tab,
                    choosing: false,
                    error: None,
                }
            });
            cx.new(|cx| Root::new(view, window, cx))
        },
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PreferencesTab {
    Apps,
    History,
    Files,
    Ssh,
    Ai,
}

struct Preferences {
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    ai: AiPreferences,
    ssh_refresh: Entity<InputState>,
    tree_indent: Entity<InputState>,
    row_height: Entity<InputState>,
    tab: PreferencesTab,
    choosing: bool,
    error: Option<String>,
}

impl Preferences {
    fn select_tab(&mut self, tab: PreferencesTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.error = None;
            cx.notify();
        }
    }

    fn tabs(&self, cx: &Context<Self>) -> Div {
        let tabs = [
            ("Applications", PreferencesTab::Apps),
            ("Commit History", PreferencesTab::History),
            ("Files", PreferencesTab::Files),
            ("SSH", PreferencesTab::Ssh),
            ("AI", PreferencesTab::Ai),
        ];
        let tabs =
            tabs.into_iter().filter(|&(_, tab)| !cfg!(windows) || tab != PreferencesTab::Apps);
        div().flex().flex_wrap().gap_2().children(tabs.map(|(label, tab)| {
            let button = Button::new(label).small().label(label);
            let button = if self.tab == tab { button.secondary() } else { button.ghost() };
            button.on_click(cx.listener(move |this, _, _, cx| this.select_tab(tab, cx)))
        }))
    }

    fn history_form(&self, selected: CiScope, cx: &Context<Self>) -> Div {
        let preferences = cx.weak_entity();
        div().flex().items_center().justify_between().gap_3().child("CI badges").child(
            Button::new("ci-scope")
                .small()
                .secondary()
                .label(ci_scope_label(selected))
                .icon(IconName::ChevronDown)
                .dropdown_menu(move |menu, _, _| {
                    CiScope::ALL.into_iter().fold(menu, |menu, scope| {
                        let preferences = preferences.clone();
                        menu.item(
                            PopupMenuItem::new(ci_scope_label(scope))
                                .checked(scope == selected)
                                .on_click(move |_, _, cx| {
                                    let _ = preferences.update(cx, |this, cx| {
                                        this.set_ci_scope(scope, cx);
                                    });
                                }),
                        )
                    })
                }),
        )
    }

    fn set_ci_scope(&mut self, scope: CiScope, cx: &mut Context<Self>) {
        let result = self
            .workspace
            .update(cx, |workspace, cx| {
                let mut settings = workspace.settings.clone();
                if settings.ci_scope != scope {
                    settings.ci_scope = scope;
                    workspace.store_preferences(settings, cx)?;
                    workspace.refresh_ci(cx);
                }
                Ok(())
            })
            .and_then(|result| result);
        self.error = result.err().map(|error| format!("{error:#}"));
        cx.notify();
    }

    fn tree_form(&self, settings: Option<&Settings>, cx: &Context<Self>) -> Div {
        let enabled = settings.is_some();
        let field = |label: &'static str, input: &Entity<InputState>, hint: &'static str| {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_1()
                .text_sm()
                .child(label)
                .child(Input::new(input).aria_label(label))
                .child(div().text_color(cx.theme().muted_foreground).child(hint))
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(field("File tree indent (px)", &self.tree_indent, "4–32. Default: 16."))
                    .child(field("Row height (px)", &self.row_height, "20–48. Default: 22."))
                    .child(
                        Button::new("save-file-layout")
                            .primary()
                            .label("Save")
                            .disabled(!enabled)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_file_layout(cx))),
                    ),
            )
            .child(
                Checkbox::new("count-svg-lines")
                    .label("Count SVG line changes")
                    .checked(settings.is_some_and(|s| s.count_svg_lines))
                    .disabled(!enabled)
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.update_file_settings(|s| s.count_svg_lines = *checked, cx)
                    })),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Include SVG file additions and deletions in +/− totals. Default: off."),
            )
            .child(
                Checkbox::new("show-svg-code")
                    .label("Show SVG code in Git Changes")
                    .checked(settings.is_none_or(|s| s.show_svg_code))
                    .disabled(!enabled)
                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                        this.update_file_settings(|s| s.show_svg_code = *checked, cx)
                    })),
            )
    }

    fn update_file_settings(&mut self, edit: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        let result = self
            .workspace
            .update(cx, |workspace, cx| {
                let mut settings = workspace.settings.clone();
                edit(&mut settings);
                if settings != workspace.settings {
                    workspace.store_preferences(settings, cx)?;
                }
                Ok(())
            })
            .and_then(|result| result);
        self.error = result.err().map(|error| format!("{error:#}"));
        cx.notify();
    }

    fn apply_file_layout(&mut self, cx: &mut Context<Self>) {
        self.error = self.save_file_layout(cx).err().map(|error| format!("{error:#}"));
        cx.notify();
    }

    fn save_file_layout(&self, cx: &mut Context<Self>) -> Result<()> {
        let indent = parse_tree_indent(self.tree_indent.read(cx).value().as_ref())?;
        let height = parse_file_row_height(self.row_height.read(cx).value().as_ref())?;
        self.workspace.update(cx, |workspace, cx| {
            let mut settings = workspace.settings.clone();
            if settings.file_tree_indent != indent || settings.file_row_height != height {
                settings.file_tree_indent = indent;
                settings.file_row_height = height;
                workspace.store_preferences(settings, cx)?;
            }
            Ok(())
        })?
    }

    fn ssh_form(&self, enabled: bool, cx: &Context<Self>) -> Div {
        let label = "Auto-refresh interval (seconds)";
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_sm().child(label))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(120.)).child(Input::new(&self.ssh_refresh).aria_label(label)))
                    .child(
                        Button::new("save-ssh-refresh")
                            .primary()
                            .label("Save")
                            .disabled(!enabled)
                            .on_click(cx.listener(|this, _, _, cx| this.apply_ssh_refresh(cx))),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("SSH tabs refresh when activated. Set 0 to disable periodic refresh."),
            )
    }

    fn apply_ssh_refresh(&mut self, cx: &mut Context<Self>) {
        self.error = self.save_ssh_refresh(cx).err().map(|error| format!("{error:#}"));
        cx.notify();
    }

    fn save_ssh_refresh(&self, cx: &mut Context<Self>) -> Result<()> {
        let seconds: u32 = self
            .ssh_refresh
            .read(cx)
            .value()
            .trim()
            .parse()
            .context("Enter a non-negative whole number of seconds.")?;
        self.workspace.update(cx, |workspace, cx| {
            let mut settings = workspace.settings.clone();
            if settings.ssh_refresh_seconds != seconds {
                settings.ssh_refresh_seconds = seconds;
                workspace.store_preferences(settings, cx)?;
                if workspace.tree().is_some_and(|tree| !tree.repo.is_local()) {
                    workspace.watch_active(cx);
                }
            }
            Ok(())
        })?
    }

    fn update_apps(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut RepositoryApps) -> Result<bool>,
    ) {
        let result = self
            .workspace
            .update(cx, |workspace, cx| workspace.edit_apps(cx, edit))
            .and_then(|result| result);
        self.error = result.err().map(|error| format!("{error:#}"));
        cx.notify();
    }

    #[cfg(target_os = "macos")]
    fn add(&mut self, cx: &mut Context<Self>) {
        use gitui_rs::repository_app::macos::choose_application;
        self.choosing = true;
        self.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let chosen = choose_application().await;
            let _ = this.update(cx, |this, cx| {
                this.choosing = false;
                this.update_apps(cx, |apps| {
                    let Some(path) = chosen? else {
                        return Ok(false);
                    };
                    apps.add(RepositoryApp::from_bundle(path)?)?;
                    Ok(true)
                });
            });
        })
        .detach();
    }

    #[cfg(not(target_os = "macos"))]
    fn add(&mut self, cx: &mut Context<Self>) {
        self.error = Some("Adding macOS applications requires macOS".into());
        cx.notify();
    }

    fn app_row(
        &self,
        workspace: &Workspace,
        app: &RepositoryApp,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = app.bundle_id.clone();
        let apps = &workspace.settings.repository_apps;
        let actions = apps.actions(&id).collect::<Vec<_>>();
        let preferences = cx.weak_entity();
        div()
            .id(gpui::SharedString::from(id.clone()))
            .flex()
            .items_center()
            .gap_3()
            .p_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .can_drop({
                let id = id.clone();
                move |item, _, _| item.downcast_ref::<DraggedApp>().is_some_and(|drag| drag.0 != id)
            })
            .drag_over::<DraggedApp>(|style, _, _, cx| style.bg(cx.theme().tokens.drop_target))
            .on_drop(cx.listener({
                let id = id.clone();
                move |this, drag: &DraggedApp, _, cx| {
                    this.update_apps(cx, |apps| Ok(apps.reorder(&drag.0, &id)));
                }
            }))
            .child(workspace.app_icon(app, 24., false))
            .child(div().flex_1().min_w_0().text_ellipsis().child(app.name.clone()))
            .child(div().text_color(cx.theme().muted_foreground).child(match app.placement {
                AppPlacement::Toolbar => "Toolbar",
                AppPlacement::Menu => "Open In menu",
            }))
            .child(
                Button::new("manage")
                    .small()
                    .ghost()
                    .icon(IconName::Ellipsis)
                    .tooltip("Manage Application")
                    .accessibility_label(format!("Manage {}", app.name))
                    .dropdown_menu(move |menu, _, _| app_menu(menu, &preferences, &id, &actions)),
            )
            .when(apps.all().len() > 1, |row| row.child(drag_handle(app, cx)))
    }

    fn app_list(&self, workspace: Option<&Workspace>, cx: &Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        div()
            .id("applications")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .rounded_md()
            .when_some(workspace, |list, workspace| {
                let apps = workspace.settings.repository_apps.all();
                list.children(apps.iter().map(|app| self.app_row(workspace, app, cx))).when(
                    apps.is_empty(),
                    |list| {
                        list.child(
                            div()
                                .p_4()
                                .text_color(theme.muted_foreground)
                                .child("No applications added"),
                        )
                    },
                )
            })
    }

    fn app_footer(&self, enabled: bool, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .justify_between()
            .child(
                Button::new("add-app")
                    .secondary()
                    .label("Add Application…")
                    .disabled(!enabled)
                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
            )
            .child(
                Button::new("done")
                    .primary()
                    .label("Done")
                    .on_click(|_, window, _| window.remove_window()),
            )
    }
}

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let workspace = self.workspace.upgrade();
        let description =
            "Choose which apps open the current repository from the toolbar or Open In menu.";
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.muted)
            .text_color(theme.foreground)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseRepository, window, _| window.remove_window()))
            .child(TitleBar::new().child("Settings"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .p_5()
                    .gap_3()
                    .child(self.tabs(cx))
                    .when(self.tab == PreferencesTab::Ai, |body| body.child(self.ai.form(cx)))
                    .when(self.tab == PreferencesTab::Files, |body| {
                        let settings = workspace.as_ref().map(|w| &w.read(cx).settings);
                        body.child(self.tree_form(settings, cx))
                    })
                    .when(self.tab == PreferencesTab::Ssh, |body| {
                        body.child(self.ssh_form(workspace.is_some(), cx))
                    })
                    .when(self.tab == PreferencesTab::History, |body| {
                        body.when_some(workspace.as_ref(), |body, workspace| {
                            body.child(self.history_form(workspace.read(cx).settings.ci_scope, cx))
                        })
                    })
                    .when(self.tab == PreferencesTab::Apps, |body| {
                        body.child(
                            div().text_sm().text_color(theme.muted_foreground).child(description),
                        )
                        .child(self.app_list(workspace.as_ref().map(|entity| entity.read(cx)), cx))
                    })
                    .when_some(self.error.clone(), |body, error| {
                        body.child(div().text_sm().text_color(theme.danger).child(error))
                    })
                    .when(self.tab == PreferencesTab::Ai, |body| {
                        body.child(self.ai.footer(workspace.is_some(), cx))
                    })
                    .when(self.tab == PreferencesTab::Apps, |body| {
                        body.child(self.app_footer(workspace.is_some() && !self.choosing, cx))
                    }),
            )
    }
}

fn ci_scope_label(scope: CiScope) -> &'static str {
    match scope {
        CiScope::Off => "Off",
        CiScope::Hours24 => "Last 24 hours",
        CiScope::Days3 => "Last 3 days",
        CiScope::Days7 => "Last 7 days",
        CiScope::Commits5 => "Last 5 commits",
        CiScope::Commits10 => "Last 10 commits",
        CiScope::Commits20 => "Last 20 commits",
    }
}

#[derive(Clone)]
struct DraggedApp(String);

impl Render for DraggedApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        grip(cx).shadow_md().cursor_grabbing()
    }
}

fn drag_handle(app: &RepositoryApp, cx: &App) -> Stateful<Div> {
    grip(cx)
        .id("reorder")
        .aria_label(format!("Reorder {}", app.name))
        .cursor_grab()
        .tooltip(|window, cx| Tooltip::new("Drag to Reorder").build(window, cx))
        .on_drag(DraggedApp(app.bundle_id.clone()), |drag, _, _, cx| cx.new(|_| drag.clone()))
}

fn grip(cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(26.))
        .flex_shrink_0()
        .rounded_md()
        .bg(cx.theme().muted)
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(IconName::Menu).size(px(14.)))
}

fn app_menu(
    mut menu: PopupMenu,
    preferences: &WeakEntity<Preferences>,
    id: &str,
    actions: &[AppEdit],
) -> PopupMenu {
    for &edit in actions {
        let label = match edit {
            AppEdit::Earlier => "Move Up",
            AppEdit::Later => "Move Down",
            AppEdit::Place(AppPlacement::Toolbar) => "Move to Toolbar",
            AppEdit::Place(AppPlacement::Menu) => "Move to Open In Menu",
            AppEdit::Remove => "Remove",
        };
        let preferences = preferences.clone();
        let id = id.to_owned();
        let item = if edit == AppEdit::Remove {
            menu = menu.separator();
            PopupMenuItem::new(label).danger()
        } else {
            PopupMenuItem::new(label)
        };
        menu = menu.item(item.on_click(move |_, _, cx| {
            let _ = preferences
                .update(cx, |this, cx| this.update_apps(cx, |apps| Ok(apps.edit(&id, edit))));
        }));
    }
    menu
}
