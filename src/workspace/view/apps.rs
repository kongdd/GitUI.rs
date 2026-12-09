use std::sync::{Arc, LazyLock};

use gitui_rs::repository_app::{
    REX_BUNDLE_ID, RepositoryApp, ReviewEditor, VSCODE_BUNDLE_ID, ZED_BUNDLE_ID,
};
use gpui::{
    Context, Div, Image, SharedString, StyledImage, WeakEntity, div, img, prelude::*, px, rgb,
};
use gpui_component::{
    Icon, IconName,
    button::Button,
    menu::{DropdownMenu, PopupMenuItem},
};

use super::{
    Workspace,
    chrome::{CONTROL, compact_button},
    row, svg_image,
};

static VSCODE: LazyLock<Arc<Image>> =
    LazyLock::new(|| svg_image(include_bytes!("../../../assets/icons/vscode.svg")));
static ZED: LazyLock<Arc<Image>> =
    LazyLock::new(|| svg_image(include_bytes!("../../../assets/icons/zed.svg")));
static REX: LazyLock<Arc<Image>> =
    LazyLock::new(|| svg_image(include_bytes!("../../../assets/icons/rex.svg")));

impl Workspace {
    pub(super) fn app_buttons(
        &self,
        width: f32,
        is_local: bool,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if cfg!(windows) {
            return None;
        }
        // Leave room for the fixed controls and the overflow button.
        let limit = ((width - 340.) / 34.) as usize;
        let (toolbar, menu) = self.settings.repository_apps.for_toolbar(limit, is_local);
        (!toolbar.is_empty() || !menu.is_empty()).then(|| {
            row()
                .gap_1()
                .children(toolbar.into_iter().map(|app| self.app_button(app, cx)))
                .when(!menu.is_empty(), |bar| bar.child(self.open_in_menu(menu, cx)))
        })
    }

    fn app_button(&self, app: &RepositoryApp, cx: &Context<Self>) -> Button {
        let label = format!("Open in {}", app.name);
        let icon = self.app_icon(app, 16., self.busy);
        let app = app.clone();
        compact_button(SharedString::from(app.bundle_id.clone()), &label, !self.busy)
            .bg(rgb(CONTROL))
            .child(icon)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_in_app(app.clone(), window, cx);
            }))
    }

    fn open_in_menu(&self, apps: Vec<&RepositoryApp>, cx: &Context<Self>) -> impl IntoElement {
        let workspace = cx.weak_entity();
        let apps = apps.into_iter().cloned().collect::<Vec<_>>();
        compact_button("open-in", "Open In", !self.busy)
            .bg(rgb(CONTROL))
            .icon(IconName::Ellipsis)
            .dropdown_menu(move |menu, _, cx| {
                let Some(entity) = workspace.upgrade() else {
                    return menu;
                };
                let this = entity.read(cx);
                apps.iter().fold(menu, |menu, app| {
                    menu.item(open_in_item(app.clone(), this.app_image(app), workspace.clone()))
                })
            })
    }

    pub(in crate::workspace) fn app_icon(
        &self,
        app: &RepositoryApp,
        size: f32,
        muted: bool,
    ) -> Div {
        app_icon(self.app_image(app), size, muted)
    }

    fn app_image(&self, app: &RepositoryApp) -> Option<Arc<Image>> {
        if app.path.is_none() {
            let asset = match app.bundle_id.as_str() {
                VSCODE_BUNDLE_ID => Some(&VSCODE),
                ZED_BUNDLE_ID => Some(&ZED),
                REX_BUNDLE_ID => Some(&REX),
                _ => None,
            };
            if let Some(asset) = asset {
                return Some(Arc::clone(asset));
            }
        }
        self.app_icons
            .borrow_mut()
            .entry(app.bundle_id.clone())
            .or_insert_with(|| native_image(app))
            .clone()
    }
}

fn open_in_item(
    app: RepositoryApp,
    asset: Option<Arc<Image>>,
    workspace: WeakEntity<Workspace>,
) -> PopupMenuItem {
    icon_item(app.name.clone().into(), asset).on_click(move |_, window, cx| {
        let _ = workspace.update(cx, |this, cx| this.open_in_app(app.clone(), window, cx));
    })
}

pub(super) fn editor_item(editor: ReviewEditor) -> PopupMenuItem {
    let (name, icon) = match editor {
        ReviewEditor::VsCode => ("Open in VS Code", &VSCODE),
        ReviewEditor::Zed => ("Open in Zed", &ZED),
    };
    icon_item(name.into(), Some(Arc::clone(icon)))
}

fn icon_item(name: SharedString, asset: Option<Arc<Image>>) -> PopupMenuItem {
    PopupMenuItem::element({
        let name = name.clone();
        move |_, _| row().gap_2().child(app_icon(asset.clone(), 16., false)).child(name.clone())
    })
    .accessibility_label(name)
}

fn app_icon(asset: Option<Arc<Image>>, size: f32, muted: bool) -> Div {
    div().size(px(size)).flex_shrink_0().map(|slot| match asset {
        Some(asset) => slot.child(img(asset).size_full().grayscale(muted)),
        None => slot.child(Icon::new(IconName::ExternalLink).size(px(size))),
    })
}

fn native_image(_app: &RepositoryApp) -> Option<Arc<Image>> {
    #[cfg(target_os = "macos")]
    return _app.icon_png().map(|png| Arc::new(Image::from_bytes(gpui::ImageFormat::Png, png)));
    #[cfg(not(target_os = "macos"))]
    None
}
