use std::path::Path;

use gitui_rs::patch::{
    Kind, Patch, ReviewChunk, ReviewLocation, SplitRow::*, lines, path_change_spans,
    replacement_spans, split_rows,
};

#[test]
fn split_diff_aligns_context_and_replacements_and_keeps_hunks_separate() {
    let patch = "@@ -1,3 +1,2 @@\n same\n-old\n-extra\n+new\n@@ -8,0 +9,1 @@\n+added\n";
    let lines: Vec<_> = lines(patch).collect();
    assert_eq!(
        split_rows(&lines),
        [
            Note(0),
            Code(Some(1), Some(1)),
            Code(Some(2), Some(4)),
            Code(Some(3), None),
            Note(5),
            Code(None, Some(6)),
        ]
    );
}

#[test]
fn numbers_unified_diff_lines_on_each_side() {
    let patch = "diff --git a/f b/f\nindex aaa..bbb\n--- a/f\n+++ b/f\n@@ -3,2 +4,2 @@\n-old\n+new\n same\n@@ -10 +11 @@\n-previous\n+next\n";
    let lines: Vec<_> = lines(patch).collect();
    assert_eq!(lines.len(), 7);
    assert!(lines[0].kind == Kind::Note);
    assert!(lines[1].kind == Kind::Removed);
    assert_eq!((lines[1].old, lines[1].new), (Some(3), None));
    assert!(lines[2].kind == Kind::Added);
    assert_eq!((lines[2].old, lines[2].new), (None, Some(4)));
    assert_eq!((lines[3].old, lines[3].new), (Some(4), Some(5)));
    assert_eq!((lines[5].old, lines[6].new), (Some(10), Some(11)));
    assert_eq!(lines[3].text, "same");
}

#[test]
fn reviews_renamed_lines_on_their_own_side_but_opens_the_current_file() {
    let patch = "rename from a\nrename to b\n@@ -8,3 +14,2 @@ fn main\n same\n-old\n-extra\n+new";
    let rows: Vec<_> = lines(patch).collect();
    let chunk = ReviewChunk::parse(rows[2].text).unwrap();
    let old = ReviewLocation { old_path: true, start: 8, end: 10, line: None, editor_line: 14 };
    let new = ReviewLocation { old_path: false, start: 14, end: 15, line: None, editor_line: 14 };
    assert_eq!(chunk.location(&rows[2], false), new);
    assert_eq!(chunk.location(&rows[2], true), old);
    assert_eq!(chunk.location(&rows[3], false), ReviewLocation { line: Some(14), ..new });
    assert_eq!(chunk.location(&rows[3], true), ReviewLocation { line: Some(8), ..old });
    assert_eq!(
        chunk.location(&rows[5], false),
        ReviewLocation { line: Some(10), editor_line: 15, ..old }
    );
    assert_eq!(
        chunk.location(&rows[6], true),
        ReviewLocation { line: Some(15), editor_line: 15, ..new }
    );
}

#[test]
fn removed_rows_open_next_surviving_line_or_the_end_of_the_new_range() {
    for (patch, expected) in [
        ("@@ -8,4 +14,3 @@\n first\n second\n-removed\n third", 16),
        ("@@ -8,3 +14,2 @@\n first\n second\n-removed", 15),
        ("@@ -7 +6,0 @@\n-removed", 6),
    ] {
        let row = lines(patch).find(|row| row.kind == Kind::Removed).unwrap();
        let location = row.chunk.unwrap().location(&row, true);
        assert_eq!(location.line, row.old);
        assert_eq!(location.editor_line, expected);
    }
}

#[test]
fn reviews_empty_ranges_without_targeting_an_absent_line() {
    for (header, old_path, start, end, editor_line) in [
        ("@@ -0,0 +1,3 @@", false, 1, 3, 1),
        ("@@ -7,3 +0,0 @@", true, 7, 9, 1),
        ("@@ -7 +6,0 @@", true, 7, 7, 6),
        ("@@ -0,0 +0,0 @@", false, 1, 1, 1),
    ] {
        let chunk = ReviewChunk::parse(header).unwrap();
        let row = lines(header).next().unwrap();
        for side in [false, true] {
            assert_eq!(
                chunk.location(&row, side),
                ReviewLocation { old_path, start, end, line: None, editor_line }
            );
        }
    }
}

#[test]
fn rejects_invalid_review_headers() {
    for header in [
        "rename from a",
        "@@@ -1 -1 +1 @@@",
        "@@ -1 +1",
        "@@ -1 +1 @@@",
        "@@ -1, +1 @@",
        "@@ -1 +1,x @@",
        "@@ -0 +1 @@",
        "@@ --1 +1 @@",
        "@@ -1 ++1 @@",
    ] {
        assert!(ReviewChunk::parse(header).is_none(), "{header}");
    }
    assert!(ReviewChunk::parse(&format!("@@ -1 +{},2 @@", usize::MAX)).is_none());
}

#[test]
fn numbers_blank_context_and_removed_lines_on_the_correct_sides() {
    for blank in ["\n", " \n"] {
        let patch = format!("@@ -1,5 +1,3 @@\n title\n{blank}-removed\n-\n body\n");
        let rows: Vec<_> = lines(&patch).collect();
        let context = &rows[2];
        assert!(context.kind == Kind::Context);
        assert_eq!((context.old, context.new, context.text), (Some(2), Some(2), ""));
        let removed = &rows[4];
        assert!(removed.kind == Kind::Removed);
        assert_eq!((removed.old, removed.new, removed.text), (Some(4), None, ""));
        assert_eq!((rows[5].old, rows[5].new), (Some(5), Some(3)));
    }
}

#[test]
fn image_patch_hides_only_the_binary_notice_and_keeps_the_snapshot() {
    let binary = "Binary files a/icon.png and b/icon.png differ";
    let raw = format!("old mode 100644\nnew mode 100755\n{binary}\n@@ -0,0 +1 @@\n+{binary}\n");
    let patch = Patch::for_image(Path::new("icon.png"), raw.clone().into_bytes());
    let visible: Vec<_> = patch.lines().map(|line| line.text).collect();
    assert_eq!(visible, ["old mode 100644", "new mode 100755", "@@ -0,0 +1 @@", binary]);
    assert_eq!(patch.snapshot().unwrap().as_ref(), raw);
}

#[test]
fn highlights_only_the_changed_bytes_of_balanced_replacements() {
    let patch =
        "@@ -1,2 +1,2 @@\n-\t状态: 旧版!\n-unchanged suffix\n+\t状态: 新版!\n+edited suffix\n";
    let lines: Vec<_> = lines(patch).collect();
    let spans = replacement_spans(&lines);
    assert_eq!(&lines[1].text[spans[1][0].clone()], "旧");
    assert_eq!(&lines[3].text[spans[3][0].clone()], "新");
    assert_eq!(&lines[2].text[spans[2][0].clone()], "unchang");
    assert_eq!(&lines[4].text[spans[4][0].clone()], "edit");
    assert!(spans[0].is_empty());
}

#[test]
fn path_highlights_keep_the_shared_directory_and_filename_neutral() {
    let old = "src/旧版/icons/GitUI.svg";
    let new = "src/新版/icons/GitUI.svg";
    let (removed, added) = path_change_spans(old, new);
    assert_eq!(&old[removed[0].clone()], "旧");
    assert_eq!(&new[added[0].clone()], "新");
    assert_eq!((removed.len(), added.len()), (1, 1));
}

#[test]
fn path_highlights_work_without_shared_edges() {
    assert_eq!(path_change_spans("old", "new"), (vec![0..3], vec![0..3]));
    assert_eq!(path_change_spans("x-y", "a-b"), (vec![0..1, 2..3], vec![0..1, 2..3]));
}

#[test]
fn path_highlights_only_the_inserted_suffix() {
    let (removed, added) = path_change_spans("main.rs", "main_test.rs");
    assert!(removed.is_empty());
    assert_eq!(added, vec![4..9]);
}

#[test]
fn does_not_pair_insertions_and_deletions_across_context_or_unequal_runs() {
    let patch = "@@ -1,4 +1,3 @@\n-use a;\n use b;\n+use c;\n-use d;\n-use e;\n+use f;\n";
    let lines: Vec<_> = lines(patch).collect();
    assert!(replacement_spans(&lines).iter().all(|span| span.is_empty()));
}
