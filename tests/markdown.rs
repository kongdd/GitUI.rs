use std::path::Path;

use gitui_rs::patch::{Patch, Token, lines};

fn source(patch: &Patch, index: usize) -> &str {
    lines(patch.text()).nth(index).unwrap().text
}

fn token<'a>(patch: &'a Patch, index: usize, text: &str) -> &'a Token {
    let source = source(patch, index);
    patch.tokens(index, false).iter().find(|token| &source[token.range.clone()] == text).unwrap()
}

#[test]
fn markdown_highlights_source_syntax_without_hiding_markers() {
    let diff = "@@ -0,0 +1,3 @@\n+# GitUI\n+\n+**粗体** *斜体* `git`\n";
    let patch = Patch::new(Path::new("README.MD"), diff.into());
    assert!(token(&patch, 1, "GitUI").bold);
    assert_ne!(token(&patch, 1, "#").color, token(&patch, 1, "GitUI").color);
    assert!(token(&patch, 3, "粗体").bold);
    assert!(token(&patch, 3, "斜体").italic);
    assert!(token(&patch, 3, "git").background.is_some());
    let tokens = patch.tokens(3, false);
    let highlighted: String =
        tokens.iter().map(|token| &source(&patch, 3)[token.range.clone()]).collect();
    assert_eq!(highlighted, "**粗体** *斜体* `git`");
}

#[test]
fn badge_urls_are_underlined_and_only_changed_parts_are_marked() {
    let old = "[![CI](https://example.org/badge.svg)](https://example.org/project)";
    let new = "[![CI](https://example.org/badge.svg)](https://app.example.org/project/tree/main)";
    let diff = format!("@@ -1 +1 @@\n-{old}\n+{new}\n");
    let patch = Patch::new(Path::new("README.md"), diff);
    assert!(token(&patch, 2, "https://example.org/badge.svg").underline);
    let url = token(&patch, 2, "https://app.example.org/project/tree/main");
    assert!(url.underline);
    assert_ne!(url.color, token(&patch, 2, "(").color);
    let changes: Vec<_> = patch.changed(2).iter().map(|span| &new[span.clone()]).collect();
    assert_eq!(changes, ["app.", "/tree/main"]);
    assert!(patch.changed(1).is_empty());
}
