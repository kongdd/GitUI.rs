#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(all(feature = "trial", not(debug_assertions)))]
mod startup_error;
mod workspace;

use std::{path::PathBuf, time::Duration};

use gpui::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, WindowBounds, WindowOptions, actions, px,
    rgb, size,
};
use gpui_component::{Root, Theme, TitleBar};
use workspace::{Workspace, WorkspaceWindow};

actions!(
    gitui,
    [OpenRepository, CloseRepository, OpenSettings, Refresh, Quit, PreviousFile, NextFile]
);

fn main() {
    #[cfg(all(feature = "trial", not(debug_assertions)))]
    if let Err(error) = check_trial() {
        startup_error::show("GitUI Trial", &format!("{error:#}"));
        std::process::exit(1);
    }

    let paths = std::env::args_os().skip(1).map(Into::into).collect();
    let (incoming, requests) = async_channel::unbounded();
    let app = gpui_platform::application().with_assets(gpui_kit_assets::Assets);
    app.on_open_urls(move |urls| {
        let paths: Vec<_> = urls
            .into_iter()
            .filter_map(|url| url::Url::parse(&url).ok()?.to_file_path().ok())
            .collect();
        if !paths.is_empty() {
            let _ = incoming.try_send(paths);
        }
    });
    app.on_reopen(|cx| open_workspace(Vec::new(), cx));
    app.run(move |cx| {
        init_ui(cx);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.set_menus(vec![
            Menu {
                name: "GitUI".into(),
                disabled: false,
                items: vec![
                    MenuItem::action("Settings…", OpenSettings),
                    MenuItem::separator(),
                    MenuItem::action("Quit GitUI", Quit),
                ],
            },
            Menu {
                name: "File".into(),
                disabled: false,
                items: vec![
                    MenuItem::action("Open Repository…", OpenRepository),
                    MenuItem::action("Close Repository Tab", CloseRepository),
                    MenuItem::action("Refresh", Refresh),
                ],
            },
        ]);
        open_workspace(paths, cx);
        cx.spawn(async move |cx| {
            while let Ok(paths) = requests.recv().await {
                cx.update(|cx| open_workspace(paths, cx));
            }
        })
        .detach();
        cx.activate(true);
    });
}

#[cfg(all(feature = "trial", not(debug_assertions)))]
fn check_trial() -> anyhow::Result<()> {
    use craft_license::{TrialRecord, check_startup};

    #[cfg(target_os = "macos")]
    let record = TrialRecord::Keychain("io.github.kongdd.gitui.license");
    #[cfg(not(target_os = "macos"))]
    use anyhow::Context;
    #[cfg(windows)]
    let path =
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is unavailable")?)
            .join("GitUI")
            .join("trial");
    #[cfg(not(any(target_os = "macos", windows)))]
    let path =
        std::env::home_dir().context("Home directory is unavailable")?.join(".config/gitui/trial");
    #[cfg(not(target_os = "macos"))]
    let record = TrialRecord::File(&path);
    check_startup(record)
}

fn bind_shortcuts(cx: &mut App) {
    let shortcuts: [(&str, Box<dyn gpui::Action>); 5] = [
        ("secondary-o", Box::new(OpenRepository)),
        ("secondary-w", Box::new(CloseRepository)),
        ("secondary-,", Box::new(OpenSettings)),
        ("secondary-r", Box::new(Refresh)),
        ("secondary-q", Box::new(Quit)),
    ];
    let shortcuts = shortcuts.map(|(key, action)| {
        KeyBinding::load(key, action, None, false, None, cx).expect("Valid GitUI shortcut")
    });
    cx.bind_keys(shortcuts.into_iter().chain([
        KeyBinding::new("left", PreviousFile, Some("GitUI && !Input")),
        KeyBinding::new("right", NextFile, Some("GitUI && !Input")),
    ]));
}

fn init_ui(cx: &mut App) {
    gpui_component::init(cx);
    bind_shortcuts(cx);
    workspace::init_push_menu(cx);
    Theme::update(cx, |theme| {
        theme.accent = rgb(0x006bd6).into();
        theme.accent_foreground = gpui::white();
        theme.popover = rgb(0xfcfcfd).into();
    });
    let theme = Theme::global_mut(cx);
    theme.primary = rgb(0x176fbd).into();
    theme.primary_hover = rgb(0x1563a8).into();
    theme.primary_active = rgb(0x12548e).into();
    theme.primary_foreground = gpui::white();
}

fn open_workspace(paths: Vec<PathBuf>, cx: &mut App) {
    if let Some(window) =
        cx.windows().into_iter().filter_map(|window| window.downcast::<Root>()).find(|window| {
            window
                .read(cx)
                .is_ok_and(|root| root.view().clone().downcast::<WorkspaceWindow>().is_ok())
        })
    {
        let _ = window.update(cx, |root, window, cx| {
            window.activate_window();
            if let Ok(view) = root.view().clone().downcast::<WorkspaceWindow>() {
                let workspace = view.read(cx).0.clone();
                workspace.update(cx, |this, cx| this.open(paths, window, cx));
            }
        });
        return;
    }
    let bounds = Bounds::centered(None, size(px(1280.), px(780.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(800.), px(460.))),
            // Keep interaction feedback at 60 Hz in Low Power Mode; idle windows still sleep.
            low_power_frame_interval: Some(Duration::from_micros(16_667)),
            ..TitleBar::window_options()
        },
        |window, cx| {
            let view = cx.new(|cx| Workspace::new(paths, window, cx));
            let view = cx.new(|_| WorkspaceWindow(view));
            cx.new(|cx| Root::new(view, window, cx))
        },
    )
    .expect("Open GitUI window");
}
