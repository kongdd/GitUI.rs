use std::{
    path::Path,
    sync::{Arc, LazyLock},
};

use gpui::{Image, Img, img, prelude::*, px};

use super::svg_image;

// vscode-icons 13.0.0 (MIT), except Typst from Simple Icons (CC0).
// Cache the SVG once per icon, not once per visible row.
macro_rules! icon {
    ($name:literal) => {{
        static IMAGE: LazyLock<Arc<Image>> = LazyLock::new(|| {
            svg_image(include_bytes!(concat!("../../../assets/vscode-icons/", $name, ".svg")))
        });
        img(IMAGE.clone()).size(px(16.)).flex_shrink_0()
    }};
}

pub(super) fn directory(path: &Path) -> Img {
    match path.file_name().and_then(|s| s.to_str()).unwrap_or_default() {
        "src" | "R" => icon!("folder_type_src"),
        "docs" => icon!("folder_type_docs"),
        "tests" => icon!("folder_type_test"),
        "scripts" => icon!("folder_type_script"),
        "assets" => icon!("folder_type_asset"),
        "data" => icon!("folder_type_db"),
        "figures" => icon!("folder_type_images"),
        "examples" => icon!("folder_type_notebooks"),
        ".github" => icon!("folder_type_github"),
        ".vscode" => icon!("folder_type_vscode"),
        _ => icon!("default_folder"),
    }
}

pub(super) fn file(path: &Path) -> Img {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    match name.as_str() {
        "makefile" => return icon!("file_type_config"),
        "license" | "license.md" | "license.txt" => return icon!("file_type_license"),
        ".env" => return icon!("file_type_dotenv"),
        _ if name.starts_with(".env.") => return icon!("file_type_dotenv"),
        _ => {}
    }
    match name.rsplit('.').next().unwrap_or_default() {
        "jl" => icon!("file_type_julia"),
        "rs" => icon!("file_type_rust"),
        "r" | "rd" | "rprofile" => icon!("file_type_r"),
        "rproj" => icon!("file_type_rproj"),
        "tex" | "bib" => icon!("file_type_tex"),
        "csv" | "tsv" => icon!("file_type_csv"),
        "ipynb" => icon!("file_type_jupyter"),
        "swift" => icon!("file_type_swift"),
        "lua" => icon!("file_type_lua"),
        "ps1" => icon!("file_type_powershell"),
        "rmd" => icon!("file_type_rmd"),
        "qmd" => icon!("file_type_quarto"),
        "typ" => icon!("file_type_typst"),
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
