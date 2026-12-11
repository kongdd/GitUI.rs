use std::{
    io::Cursor,
    path::Path,
    sync::{Arc, LazyLock},
};

use anyhow::Result;
use gitui_rs::{
    git::{Area, Change, ChangeSide, Repository},
    patch::Patch,
};
use gpui::{App, AppContext, Context, Entity, RenderImage};
use image::{DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

use super::{Page, Tab, Workspace};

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
        let [before, after] =
            [ChangeSide::Before, ChangeSide::After].map(|side| change_image(repo, change, side));
        if before.is_none() && after.is_none() {
            return Ok(Self::Text(repo.change_patch(change, false)?));
        }
        let complete = match (change.area, change.file.code) {
            (Area::Untracked, _) | (_, 'A') => after.is_some(),
            (_, 'D') => before.is_some(),
            _ => before.is_some() && after.is_some(),
        };
        let patch = repo.change_patch(change, complete)?;
        let visible = patch.lines().next().is_some();
        Ok(Self::Image {
            before,
            after,
            deleted: change.file.code == 'D',
            patch: visible.then_some(patch),
        })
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

fn change_image(repo: &Repository, change: &Change, side: ChangeSide) -> Option<Arc<RenderImage>> {
    let path = side.path(&change.file);
    let read = || repo.change_contents(change, side, MAX_IMAGE_BYTES);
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

    let tree = usvg::Tree::from_str(std::str::from_utf8(bytes).ok()?, &OPTIONS).ok()?;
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

    pub(super) fn load_commit_stats(&mut self, cx: &mut Context<Workspace>) {
        let Page::Commit(index) = self.tree.page else {
            return;
        };
        if self.tree.commit_files.is_empty() {
            return;
        }
        let (repo, commits) = (self.tree.repo.clone(), self.tree.catalog.commits.clone());
        let id = commits[index].id().to_owned();
        let task =
            cx.background_executor().spawn(async move { repo.commit_files(&commits[index]) });
        let tab_id = self.message.entity_id();
        self.commit_stats_job = Some(cx.spawn(async move |this, cx| {
            let files = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(tab) = this.tab_by_id(tab_id) else {
                    return;
                };
                tab.commit_stats_job.take();
                if let (Page::Commit(index), Ok(files)) = (tab.tree.page, files)
                    && tab.tree.catalog.commits[index].id() == id
                {
                    tab.tree.commit_files = files.into();
                    cx.notify();
                }
            });
        }));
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
