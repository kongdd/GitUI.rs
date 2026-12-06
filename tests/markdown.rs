use std::path::Path;

use gitui_rs::patch::{MarkdownLine, Patch};

fn addition(source: &str) -> Patch {
    let body: String = source.lines().map(|line| format!("+{line}\n")).collect();
    Patch::new(Path::new("README.MD"), format!("@@ -0,0 +1,{} @@\n{body}", source.lines().count()))
}

fn row(patch: &Patch, index: usize) -> &MarkdownLine {
    patch.markdown(index, false).unwrap()
}

#[test]
fn renders_headings_emphasis_code_links_and_escapes() {
    let patch = addition(
        "## 标题 ##\n\n**粗体 *斜体***、`git`、[文档](https://example.org)、\\* &amp;\n\n~~旧版~~",
    );
    let title = row(&patch, 1);
    assert_eq!(title.text, "标题");
    assert_eq!(title.runs[0].1.heading, 2);
    let line = row(&patch, 3);
    assert_eq!(line.text, "粗体 斜体、git、文档、* &");
    let styles: Vec<_> =
        line.runs.iter().map(|(range, style)| (&line.text[range.clone()], style)).collect();
    assert!(styles.iter().any(|(text, style)| *text == "斜体" && style.bold && style.italic));
    assert!(styles.iter().any(|(text, style)| *text == "git" && style.code));
    assert!(styles.iter().any(|(text, style)| *text == "文档" && style.link));
    assert!(row(&patch, 5).runs[0].1.strike);
}

#[test]
fn renders_block_markdown_on_original_rows() {
    let patch = addition(
        "Title\n=====\n\n> Quote\n> Next\n\n- List\n  - Nested\n- [x] Task\n\n3. One\n3. Two\n\n```text\n**literal**\nsecond\n```\n\n---",
    );
    let rows: Vec<_> = (1..=19).map(|index| row(&patch, index).text.as_str()).collect();
    assert_eq!(
        rows,
        [
            "Title",
            "",
            "",
            "│ Quote",
            "│ Next",
            "",
            "• List",
            "  • Nested",
            "• ☑ Task",
            "",
            "3. One",
            "4. Two",
            "",
            "",
            "**literal**",
            "second",
            "",
            "",
            "────────"
        ]
    );
    assert_eq!(row(&patch, 1).runs[0].1.heading, 1);
    assert!(row(&patch, 15).runs[0].1.code);
}

#[test]
fn renders_sides_independently_and_projects_inline_changes_onto_visible_text() {
    let source = "@@ -1,2 +1,2 @@\n-**旧版** `git`\n+**新版** `git`\n same\n@@ -8 +8 @@\n- - [ ] check\n+ - [x] check\n";
    let patch = Patch::new(Path::new("README.md"), source.into());
    for (index, old, text, changed) in [
        (1, true, "旧版 git", "旧"),
        (2, false, "新版 git", "新"),
        (5, true, "• ☐ check", "☐ "),
        (6, false, "• ☑ check", "☑ "),
    ] {
        let line = patch.markdown(index, old).unwrap();
        assert_eq!(line.text, text);
        assert_eq!(&line.text[line.changed.clone()], changed);
    }
    assert_eq!(row(&patch, 3).text, "same");
}

#[test]
fn highlighted_source_keeps_badge_urls_and_their_changes_visible() {
    let source = "@@ -1 +1 @@\n-[![CI](badge.svg)](https://old.example.org)\n+[![CI](badge.svg)](https://new.example.org)\n";
    let patch = Patch::new(Path::new("README.md"), source.into());
    let added = gitui_rs::patch::lines(patch.text()).nth(2).unwrap().text;
    let tokens = patch.tokens(2, false);
    let highlighted: String = tokens.iter().map(|token| &added[token.range.clone()]).collect();
    assert_eq!(highlighted, "[![CI](badge.svg)](https://new.example.org)");
    assert_eq!(&added[patch.changed(2)], "new");
    assert_eq!(row(&patch, 2).text, "CI");
    assert!(row(&patch, 2).changed.is_empty());
}

#[test]
fn multiline_emphasis_and_code_keep_their_rows() {
    let patch = addition("**first\nsecond**\n\n`` a`b `` and `one\ntwo`");
    for index in 1..=2 {
        assert!(row(&patch, index).runs[0].1.bold);
    }
    assert_eq!(row(&patch, 4).text, "a`b and one");
    assert_eq!(row(&patch, 5).text, "two");
    assert!(row(&patch, 5).runs[0].1.code);
}

#[test]
fn markdown_does_not_join_discontinuous_hunks_or_execute_markup() {
    let source =
        "@@ -0,0 +1,2 @@\n+```\n+one\n@@ -8,0 +8,3 @@\n+**two**\n+\n+<script>example()</script>\n";
    let patch = Patch::new(Path::new("README.md"), source.into());
    assert!(row(&patch, 2).runs[0].1.code);
    assert_eq!(row(&patch, 4).text, "two");
    assert!(row(&patch, 4).runs[0].1.bold);
    assert_eq!(row(&patch, 6).text, "<script>example()</script>");
    assert_eq!(row(&addition("![alt](https://example.org/image.png)"), 1).text, "alt");
    assert!(Patch::new(Path::new("test.txt"), source.into()).markdown(1, false).is_none());
}
