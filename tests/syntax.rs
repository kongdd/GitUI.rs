use std::{collections::HashSet, path::Path};

use gitui_rs::patch::{Patch, VISIBLE_LINES};

fn addition(name: &str, text: &str) -> Patch {
    let added: String = text.lines().map(|line| format!("+{line}\n")).collect();
    Patch::new(Path::new(name), format!("@@ -0,0 +1,{} @@\n{added}", text.lines().count()))
}

#[test]
fn highlights_many_languages_and_known_filenames() {
    for (name, text) in [
        ("main.rs", "fn main() { println!(\"你好\"); }"),
        ("main.c", "int main() { return 42; }"),
        ("main.cpp", "auto main() -> int { return 42; }"),
        ("main.go", "func main() { fmt.Println(42) }"),
        ("Main.java", "class Main { private int value = 42; }"),
        ("main.swift", "let value: Int = 42"),
        ("main.PY", "def main(): return 'hello'"),
        ("main.js", "const value = 'hello';"),
        ("main.tsx", "const heading = <h1 className=\"example\">Hello</h1>;"),
        ("main.kt", "val value: Int = 42"),
        ("main.lua", "local value = 42"),
        ("main.rb", "def main; puts 'hello'; end"),
        ("main.jl", "function main(); return 42; end"),
        ("main.ex", "def main, do: :ok"),
        ("main.sql", "SELECT id FROM users WHERE active = 1;"),
        ("settings.toml", "name = \"gitui\""),
        ("Dockerfile", "FROM alpine:3 AS build"),
        ("Makefile", "all: $(TARGETS)"),
    ] {
        let patch = addition(name, text);
        let tokens = patch.tokens(1, false);
        let colors: HashSet<_> = tokens.iter().map(|token| token.color).collect();
        assert!(colors.len() > 1, "{name}: {tokens:?}");
        let rebuilt: String = tokens.iter().map(|token| &text[token.range.clone()]).collect();
        assert_eq!(rebuilt, text, "{name}");
        assert!(patch.tokens(1, true).is_empty(), "{name}");
    }
}

#[test]
fn first_line_detection_works_for_extensionless_scripts() {
    let patch = addition("script", "#!/usr/bin/env python3\n\tprint('中文')");
    let python = addition("script.py", "#!/usr/bin/env python3\n\tprint('中文')");
    assert!(!patch.tokens(2, false).is_empty());
    assert_eq!(patch.tokens(2, false), python.tokens(2, false));
}

#[test]
fn each_side_keeps_its_own_multiline_state_until_a_gap() {
    let text =
        "@@ -1,2 +1,2 @@\n-/*\n+// comment\n let value = 42;\n@@ -8 +8 @@\n let value = 42;\n";
    let patch = Patch::new(Path::new("main.rs"), text.into());
    assert!(!patch.tokens(1, true).is_empty());
    assert!(patch.tokens(1, false).is_empty());
    assert!(patch.tokens(2, true).is_empty());
    assert_ne!(patch.tokens(3, true), patch.tokens(3, false));
    assert_eq!(patch.tokens(5, true), patch.tokens(5, false));
    assert_eq!(patch.tokens(3, false), patch.tokens(5, false));
    assert!(patch.tokens(4, false).is_empty());
}

#[test]
fn unknown_files_and_large_content_can_remain_plain() {
    let patch = addition("unknown.zzz", "fn example() {}");
    assert!(patch.tokens(1, false).is_empty());
    let binary = Patch::new(Path::new("main.rs"), "Binary files differ".into());
    assert!(binary.tokens(0, false).is_empty());

    let long = "x".repeat(10_000);
    let patch = addition("main.rs", &format!("/*\n{long}\nlet value = 42;"));
    let short = addition("main.rs", "let value = 42;");
    assert!(patch.tokens(2, false).is_empty());
    assert_eq!(patch.tokens(3, false), short.tokens(1, false));
    let patch = addition("main.rs", &format!("fn main() {{}}\n{}", long.repeat(30)));
    assert!(patch.tokens(1, false).is_empty());

    let patch = addition("main.rs", &"let value = 42;\n".repeat(VISIBLE_LINES));
    assert!(!patch.tokens(VISIBLE_LINES - 1, false).is_empty());
    assert!(patch.tokens(VISIBLE_LINES, false).is_empty());
}
