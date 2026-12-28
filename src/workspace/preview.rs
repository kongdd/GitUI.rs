use std::{
    io::Cursor,
    path::Path,
    sync::{Arc, LazyLock},
};

use anyhow::Result;
use gitui_rs::{
    git::{Area, Change, ChangeSide, ChangedFile, CommitSummary, Repository},
    patch::Patch,
};
use gpui::{App, AppContext, Context, Entity, RenderImage};
use image::{DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

use super::{Page, Summary, Tab, Workspace};

#[cfg(test)]
#[path = "../../tests/workspace/svg_preview.rs"]
mod tests;

const MAX_JOBS: usize = 4;
const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
const PREVIEW_WIDTH: u32 = 1280;
const PREVIEW_HEIGHT: u32 = 720;
const SVG_ICON_SIZE: f32 = 192.;

pub(super) type CachedPreview = FilePreview<Entity<Arc<RenderImage>>>;

#[derive(PartialEq)]
pub(super) enum FilePreview<I = Arc<RenderImage>> {
    Text(Patch),
    Image { before: Option<I>, after: Option<I>, deleted: bool, patch: Option<Patch> },
}

impl FilePreview {
    pub(super) fn working(repo: &Repository, change: &Change) -> Result<Self> {
        Self::load(
            &change.file,
            change.area == Area::Untracked,
            |side| repo.change_contents(change, side, MAX_IMAGE_BYTES),
            |image| repo.change_patch(change, image),
        )
    }

    pub(super) fn committed(
        repo: &Repository,
        base: Option<&CommitSummary>,
        head: &CommitSummary,
        file: &ChangedFile,
    ) -> Result<Self> {
        Self::load(
            file,
            false,
            |side| repo.revision_contents(base, head, file, side, MAX_IMAGE_BYTES),
            |image| repo.revision_preview_patch(base, head, file, image),
        )
    }

    fn load(
        file: &ChangedFile,
        untracked: bool,
        read: impl Fn(ChangeSide) -> Option<Vec<u8>>,
        patch: impl FnOnce(bool) -> Result<Patch>,
    ) -> Result<Self> {
        let [before, after] = [ChangeSide::Before, ChangeSide::After]
            .map(|side| decode(side.path(file), || read(side)));
        if before.is_none() && after.is_none() {
            return Ok(Self::Text(patch(false)?));
        }
        let added = untracked || file.code == 'A';
        let deleted = file.code == 'D';
        let complete = (added || before.is_some()) && (deleted || after.is_some());
        let patch = patch(complete)?;
        let visible = patch.lines().next().is_some();
        Ok(Self::Image { before, after, deleted, patch: visible.then_some(patch) })
    }

    fn cache(self, cx: &mut App) -> CachedPreview {
        match self {
            Self::Text(patch) => FilePreview::Text(patch),
            Self::Image { before, after, deleted, patch } => FilePreview::Image {
                before: before.map(|image| cache_image(image, cx)),
                after: after.map(|image| cache_image(image, cx)),
                deleted,
                patch,
            },
        }
    }
}

fn cache_image(image: Arc<RenderImage>, cx: &mut App) -> Entity<Arc<RenderImage>> {
    cx.new(|cx: &mut Context<Arc<RenderImage>>| {
        // The sprite atlas keeps its own copy until explicitly released.
        cx.on_release(|image, cx| cx.drop_image(image.clone(), None)).detach();
        image
    })
}

fn decode(path: &Path, read: impl FnOnce() -> Option<Vec<u8>>) -> Option<Arc<RenderImage>> {
    if is_svg(path) {
        decode_svg(&read()?)
    } else {
        let format = image_format(path)?;
        decode_image(read()?, format).ok()
    }
}

fn is_svg(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
}

fn image_format(path: &Path) -> Option<ImageFormat> {
    match ImageFormat::from_path(path).ok()? {
        format @ (ImageFormat::Bmp
        | ImageFormat::Gif
        | ImageFormat::Jpeg
        | ImageFormat::Png
        | ImageFormat::WebP) => Some(format),
        _ => None,
    }
}

fn decode_svg(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    static OPTIONS: LazyLock<usvg::Options<'static>> = LazyLock::new(|| {
        let mut options = usvg::Options {
            // Repository SVGs must not load linked files or embedded images.
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            ..Default::default()
        };
        options.fontdb_mut().load_system_fonts();
        options
    });

    let svg = std::str::from_utf8(bytes).ok()?;
    let scoped = isolate_svglite_symbols(svg);
    let tree = usvg::Tree::from_str(scoped.as_deref().unwrap_or(svg), &OPTIONS).ok()?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let icon_scale = (SVG_ICON_SIZE / width.max(height)).max(1.);
    let scale = icon_scale.min(PREVIEW_WIDTH as f32 / width).min(PREVIEW_HEIGHT as f32 / height);
    let width = (width * scale).ceil().max(1.) as u32;
    let height = (height * scale).ceil().max(1.) as u32;
    let mut pixmap = Pixmap::new(width, height)?;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let pixels = RgbaImage::from_raw(width, height, pixmap.take_demultiplied())?;
    Some(render_image(pixels))
}

fn isolate_svglite_symbols(svg: &str) -> Option<String> {
    const NS: &str = "http://www.w3.org/2000/svg";
    if !svg.contains("svglite") {
        return None;
    }
    let doc = usvg::roxmltree::Document::parse(svg).ok()?;
    let root = doc.root_element();
    let layer = root.first_element_child()?;
    let defs = layer.first_element_child()?;
    if !root.has_tag_name((NS, "svg"))
        || !layer.has_tag_name((NS, "g"))
        || layer.attribute("class") != Some("svglite")
        || layer.attributes().len() != 1
        || !layer.namespaces().eq(root.namespaces())
        || !defs.has_tag_name((NS, "defs"))
    {
        return None;
    }
    let mut children = defs.children().filter(|node| node.is_element());
    let style = children.next()?;
    if !style.has_tag_name((NS, "style"))
        || !style.text()?.contains(".svglite path")
        || !children.next()?.has_tag_name((NS, "symbol"))
        || !children.all(|node| node.has_tag_name((NS, "symbol")))
    {
        return None;
    }

    // shortcut: only svglite's leading style and symbol definitions; remove when usvg
    // stops matching CSS against source ancestors outside a <use> instance.
    let start = layer.range().start;
    let defs = defs.range();
    Some([&svg[..start], &svg[defs.clone()], &svg[start..defs.start], &svg[defs.end..]].concat())
}

fn decode_image(bytes: Vec<u8>, format: ImageFormat) -> Result<Arc<RenderImage>> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    if image.width() > PREVIEW_WIDTH || image.height() > PREVIEW_HEIGHT {
        image = image.thumbnail(PREVIEW_WIDTH, PREVIEW_HEIGHT);
    }
    Ok(render_image(image.into_rgba8()))
}

fn render_image(mut pixels: RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2); // GPUI expects BGRA.
    }
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

impl Tab {
    fn needs_preview(&self, index: usize) -> bool {
        self.preview_jobs.len() < MAX_JOBS
            && !self.preview_jobs.contains_key(&index)
            && self.tree.previews.needs_load(index)
    }

    pub(super) fn finish_preview(
        &mut self,
        index: usize,
        content: Result<FilePreview>,
        cx: &mut App,
    ) {
        if self.tree.previews.finish(index, content.map(|preview| preview.cache(cx))) {
            self.summary.remeasure_file(index);
        }
    }

    pub(super) fn load_commit_files(&mut self, cx: &mut Context<Workspace>) {
        let page = self.tree.page;
        if self.tree.commit_files.is_empty() && !matches!(page, Page::Compare { .. }) {
            return;
        }
        let repo = self.tree.repo.clone();
        let catalog = self.tree.catalog.clone();
        let task = cx.background_executor().spawn(async move { page.files(&repo, &catalog) });
        // A history refresh can move both rows without replacing their file list.
        let pending = self.tree.commit_files.clone();
        let tab_id = self.message.entity_id();
        self.commit_files_job = Some(cx.spawn(async move |this, cx| {
            let files = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(tab) = this.tab_by_id(tab_id) else { return };
                if Arc::ptr_eq(&pending, &tab.tree.commit_files) {
                    tab.finish_commit_files(files, cx);
                }
            });
        }));
    }

    fn finish_commit_files(
        &mut self,
        files: Result<Vec<ChangedFile>>,
        cx: &mut Context<Workspace>,
    ) {
        self.commit_files_job.take();
        match (self.tree.page, files) {
            (page, Ok(files)) => {
                self.tree.commit_files = files.into();
                if matches!(page, Page::Compare { .. }) {
                    self.summary = Summary::new(&self.tree);
                }
            }
            (Page::Compare { head, .. }, Err(error)) => {
                self.commit_selection = Default::default();
                self.open_page(Page::Commit(head), cx);
                self.comparison_error = Some(format!("Could not compare commits: {error:#}"));
            }
            // Single commits already have a file list; only the line counts are missing.
            (_, Err(_)) => return,
        }
        cx.notify();
    }

    fn load_preview(&mut self, index: usize, cx: &mut Context<Workspace>) {
        if !self.needs_preview(index) {
            return;
        }
        let load = self.tree.preview_job(index);
        let task = cx.background_executor().spawn(async move { load() });
        let id = self.message.entity_id();
        let job = cx.spawn(async move |this, cx| {
            let content = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(tab) = this.tab_by_id(id) {
                    tab.preview_jobs.remove(&index);
                    tab.finish_preview(index, content, cx);
                    cx.notify();
                }
            });
        });
        self.preview_jobs.insert(index, job);
    }
}

impl Workspace {
    pub(super) fn request_previews(
        &self,
        indices: impl IntoIterator<Item = usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab().filter(|_| !self.busy) else { return };
        let indices: Vec<_> = indices
            .into_iter()
            .filter(|&index| tab.needs_preview(index))
            .take(MAX_JOBS - tab.preview_jobs.len())
            .collect();
        if indices.is_empty() {
            return;
        }
        let id = tab.message.entity_id();
        let workspace = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = workspace.update(cx, |this, cx| {
                if !this.busy
                    && let Some(tab) = this.tab_mut().filter(|tab| tab.message.entity_id() == id)
                {
                    for index in indices {
                        tab.load_preview(index, cx);
                    }
                }
            });
        });
    }
}
