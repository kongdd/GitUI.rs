#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod open_request;
#[cfg(any(windows, all(feature = "trial", not(debug_assertions))))]
mod startup_error;
#[cfg(windows)]
mod windows_cli;
#[cfg(windows)]
mod windows_instance;
mod workspace;

use std::{ffi::OsString, time::Duration};

use gpui::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, WindowBounds, WindowOptions, actions, px,
    rgb, size,
};
use gpui_component::{Root, Theme, TitleBar};
use open_request::{OpenRequest, SshRequest};
use workspace::{Startup, Workspace, WorkspaceWindow};

actions!(
    gitui,
    [
        OpenRepository,
        CloseRepository,
        OpenSettings,
        CommandPalette,
        GenerateCommitMessage,
        Refresh,
        Quit,
        PreviousFile,
        NextFile,
        PreviousRepository,
        NextRepository
    ]
);

fn cli_args() -> Vec<OsString> {
    #[cfg(windows)]
    return windows_cli::args();
    #[cfg(not(windows))]
    std::env::args_os().skip(1).collect()
}

fn exit_with_error(message: &str) -> ! {
    #[cfg(windows)]
    windows_cli::fail(message);
    #[cfg(not(windows))]
    {
        eprintln!("{message}");
        std::process::exit(2);
    }
}

fn main() {
    #[cfg(windows)]
    windows_cli::attach_console();
    let args = cli_args();
    #[cfg(target_os = "macos")]
    if args.len() == 1 && args[0] == gitui_rs::git::github::actions::relay::ARG {
        #[cfg(all(feature = "trial", not(debug_assertions)))]
        if let Err(error) = check_trial() {
            exit_with_error(&error.to_string());
        }
        if let Err(error) = gitui_rs::git::github::actions::relay::serve() {
            exit_with_error(&error.to_string());
        }
        return;
    }
    let request = match gitui_rs::cli::parse(args.clone()) {
        Ok(gitui_rs::cli::Command::Open(targets)) => OpenRequest::from_targets(targets),
        Ok(gitui_rs::cli::Command::Help) => {
            println!("{}", gitui_rs::cli::USAGE);
            return;
        }
        Ok(gitui_rs::cli::Command::Version) => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Ok(gitui_rs::cli::Command::FocusHerdr(_)) => {
            exit_with_error("gitui --focus-herdr is available on macOS only.")
        }
        Err(error) => exit_with_error(&format!("{error:#}")),
    };

    #[cfg(windows)]
    windows_cli::detach_console();
    #[cfg(windows)]
    let instance = match windows_instance::acquire(&args) {
        Ok(Some(instance)) => instance,
        Ok(None) => return,
        Err(error) => windows_startup_error(error),
    };

    #[cfg(all(feature = "trial", not(debug_assertions)))]
    if let Err(error) = check_trial() {
        startup_error::show("GitUI Trial", &format!("{error:#}"));
        std::process::exit(1);
    }

    let OpenRequest { paths, ssh } = request;
    let startup = Startup::start(paths);
    let (incoming, requests) = async_channel::unbounded();
    #[cfg(windows)]
    if let Err(error) = windows_instance::listen(&instance, incoming.clone()) {
        windows_startup_error(error);
    }
    let app = gpui_platform::application().with_assets(gpui_kit_assets::Assets);
    let reopen = incoming.clone();
    app.on_open_urls(move |urls| {
        let request = OpenRequest::from_urls(urls);
        if !request.paths.is_empty() || !request.ssh.is_empty() {
            let _ = incoming.try_send(request);
        }
    });
    app.on_reopen(move |_| {
        let _ = reopen.try_send(OpenRequest::default());
    });
    app.run(move |cx| {
        init_ui(cx);
        #[cfg(target_os = "macos")]
        std::thread::spawn(|| {
            if let Err(error) = gitui_rs::git::github::actions::relay::start() {
                eprintln!("SSH checks: {error:#}");
            }
        });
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
                    MenuItem::separator(),
                    MenuItem::action("Command Palette…", CommandPalette),
                ],
            },
        ]);
        let first_window = create_workspace(startup, ssh, cx);
        cx.spawn(async move |cx| {
            first_window.await.expect("Open GitUI window");
            cx.update(|cx| cx.activate(true));
            while let Ok(request) = requests.recv().await {
                if let Some(opening) = cx.update(|cx| open_workspace(request, cx)) {
                    opening.await.expect("Reopen GitUI window");
                }
            }
        })
        .detach();
    });
}

#[cfg(windows)]
fn windows_startup_error(error: std::io::Error) -> ! {
    startup_error::show("GitUI", &format!("Could not start or reuse GitUI: {error}"));
    std::process::exit(1);
}

#[cfg(all(feature = "trial", not(debug_assertions)))]
fn check_trial() -> anyhow::Result<()> {
    #[cfg(windows)]
    use std::path::PathBuf;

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
    let shortcuts: [(&str, Box<dyn gpui::Action>); 8] = [
        ("secondary-o", Box::new(OpenRepository)),
        ("secondary-w", Box::new(CloseRepository)),
        ("secondary-,", Box::new(OpenSettings)),
        ("secondary-shift-p", Box::new(CommandPalette)),
        ("secondary-shift-g", Box::new(GenerateCommitMessage)),
        ("secondary-r", Box::new(Refresh)),
        ("f5", Box::new(Refresh)),
        ("secondary-q", Box::new(Quit)),
    ];
    let shortcuts = shortcuts.map(|(key, action)| {
        KeyBinding::load(key, action, None, false, None, cx).expect("Valid GitUI shortcut")
    });
    cx.bind_keys(shortcuts.into_iter().chain([
        KeyBinding::new("left", PreviousFile, Some("GitUI && !Input")),
        KeyBinding::new("right", NextFile, Some("GitUI && !Input")),
        KeyBinding::new("left", PreviousRepository, Some("RepositoryTabs")),
        KeyBinding::new("right", NextRepository, Some("RepositoryTabs")),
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
        // Menus hardcode `text_sm` (0.875 rem), so only the rem size can shrink them.
        theme.font_size = px(15.);
    });
    let theme = Theme::global_mut(cx);
    theme.primary = rgb(0x176fbd).into();
    theme.primary_hover = rgb(0x1563a8).into();
    theme.primary_active = rgb(0x12548e).into();
    theme.primary_foreground = gpui::white();
}

type OpeningWindow = gpui::Task<anyhow::Result<gpui::WindowHandle<Root>>>;

fn open_workspace(request: OpenRequest, cx: &mut App) -> Option<OpeningWindow> {
    let OpenRequest { paths, ssh } = request;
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
                workspace.update(cx, |this, cx| {
                    this.open(paths, window, cx);
                    this.open_ssh_urls(ssh, window, cx);
                });
            }
        });
        return None;
    }
    Some(create_workspace(Startup::start(paths), ssh, cx))
}

fn create_workspace(startup: Startup, ssh: Vec<SshRequest>, cx: &mut App) -> OpeningWindow {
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
            let view = cx.new(|cx| {
                let mut workspace = Workspace::new(startup, window, cx);
                workspace.open_ssh_urls(ssh, window, cx);
                workspace
            });
            let view = cx.new(|_| WorkspaceWindow(view));
            cx.new(|cx| Root::new(view, window, cx))
        },
    )
}
