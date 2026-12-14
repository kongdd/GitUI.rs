use std::{
    path::Path,
    sync::{Arc, LazyLock},
};

use gpui::{Image, Img, img, prelude::*, px};

use super::svg_image;

// vscode-icons 13.0.0, MIT. Cache the SVG once per icon, not once per visible row.
macro_rules! icon {
    ($name:literal) => {{
        static IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
            svg_image(include_bytes!(concat!("../../../assets/vscode-icons/", $name, ".svg")))
        });
        img(IMAGE.clone()).size(px(16.)).flex_shrink_0()
    }};
}

pub(super) fn directory(path: &Path, expanded: bool) -> Img {
    match (path.ends_with("src"), expanded) {
        (true, true) => icon!("folder_type_src_opened"),
        (true, false) => icon!("folder_type_src"),
        (false, true) => icon!("default_folder_opened"),
        (false, false) => icon!("default_folder"),
    }
}

pub(super) fn file(path: &Path) -> Img {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match name.rsplit('.').next().unwrap_or_default().to_ascii_lowercase().as_str() {
        "jl" => icon!("file_type_julia"),
        "rs" => icon!("file_type_rust"),
        "r" | "rmd" => icon!("file_type_r"),
        "yaml" | "yml" => icon!("file_type_yaml"),
        "toml" => icon!("file_type_toml"),
        "md" | "mdx" => icon!("file_type_markdown"),
        "gitignore" | "gitattributes" | "gitmodules" => icon!("file_type_git"),
        "py" => icon!("file_type_python"),
        "js" | "mjs" | "cjs" => icon!("file_type_js"),
        "ts" => icon!("file_type_typescript"),
        "jsx" => icon!("file_type_reactjs"),
        "tsx" => icon!("file_type_reactts"),
        "css" | "scss" => icon!("file_type_css"),
        "html" => icon!("file_type_html"),
        "json" | "jsonc" => icon!("file_type_json"),
        "svg" => icon!("file_type_svg"),
        "png" | "jpg" | "jpeg" | "gif" | "webp" => icon!("file_type_image"),
        "sh" | "bash" | "zsh" => icon!("file_type_shell"),
        "go" => icon!("file_type_go"),
        "c" | "h" => icon!("file_type_c"),
        "cpp" | "hpp" => icon!("file_type_cpp"),
        "java" => icon!("file_type_java"),
        "xml" => icon!("file_type_xml"),
        "sql" => icon!("file_type_sql"),
        "txt" => icon!("file_type_text"),
        "dockerfile" => icon!("file_type_docker"),
        _ => icon!("default_file"),
    }
}
