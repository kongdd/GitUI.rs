use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use block2::RcBlock;
use objc2::{AnyThread, MainThreadMarker, class, msg_send, rc::Retained};
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSModalResponse, NSModalResponseOK, NSOpenPanel,
    NSWorkspace,
};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSString, NSURL, ns_string};
use objc2_uniform_type_identifiers::UTTypeApplicationBundle;

use super::{AppPlacement, RepositoryApp};

pub async fn choose_application() -> Result<Option<PathBuf>> {
    MainThreadMarker::new().context("The application picker needs the main thread")?;
    // AppKit's openPanel can return nil despite its nonnull annotation.
    let panel: Option<Retained<NSOpenPanel>> = unsafe { msg_send![class!(NSOpenPanel), openPanel] };
    let panel = panel.context("Could not open the application picker")?;
    panel.setDirectoryURL(NSURL::from_directory_path("/Applications").as_deref());
    panel.setAllowedContentTypes(&NSArray::from_slice(&[unsafe { UTTypeApplicationBundle }]));
    panel.setCanChooseDirectories(false);
    panel.setCanCreateDirectories(false);
    panel.setAllowsMultipleSelection(false);
    panel.setPrompt(Some(ns_string!("Add")));
    let (sender, receiver) = async_channel::bounded(1);
    let picker = panel.clone();
    panel.beginWithCompletionHandler(&RcBlock::new(move |response: NSModalResponse| {
        let path = if response == NSModalResponseOK {
            picker.URL().and_then(|url| url.to_file_path())
        } else {
            None
        };
        let _ = sender.try_send(path);
    }));
    Ok(receiver.recv().await?)
}

impl RepositoryApp {
    pub fn from_bundle(path: PathBuf) -> Result<Self> {
        ensure!(
            path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("app")) && path.is_dir(),
            "Choose a macOS application (.app)"
        );
        let url = NSURL::from_directory_path(&path).context("Invalid application path")?;
        let bundle =
            NSBundle::bundleWithURL(&url).context("Could not read the application bundle")?;
        let bundle_id = bundle
            .bundleIdentifier()
            .map(|id| id.to_string())
            .filter(|id| !id.is_empty())
            .context("The application has no bundle identifier")?;
        let name = [ns_string!("CFBundleDisplayName"), ns_string!("CFBundleName")]
            .into_iter()
            .find_map(|key| {
                let name = bundle
                    .objectForInfoDictionaryKey(key)?
                    .downcast::<NSString>()
                    .ok()?
                    .to_string();
                (!name.is_empty()).then_some(name)
            })
            .or_else(|| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
            .unwrap_or_else(|| bundle_id.clone());
        Ok(Self { name, bundle_id, path: Some(path), placement: AppPlacement::Toolbar })
    }

    pub fn icon_png(&self) -> Option<Vec<u8>> {
        let workspace = NSWorkspace::sharedWorkspace();
        let path =
            self.preferred_path().map(Path::to_owned).or_else(|| bundle_path(&self.bundle_id))?;
        icon_png(&workspace, &path)
    }
}

pub(super) fn bundle_path(id: &str) -> Option<PathBuf> {
    NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(id))?
        .to_file_path()
}

fn icon_png(workspace: &NSWorkspace, path: &Path) -> Option<Vec<u8>> {
    let path = NSURL::from_directory_path(path)?.path()?;
    let tiff = workspace.iconForFile(&path).TIFFRepresentation()?;
    let bitmap = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &tiff)?;
    // No output properties are needed for PNG.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}
