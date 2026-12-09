use super::*;

#[test]
fn text_preview_skips_diffstat_and_preserves_the_hunk_snapshot() {
    let raw = "diff --git a/f b/f\n@@ -0,0 +1 @@\n+Binary files a/x and b/x differ\n";
    let patch = preview_patch(Path::new("f"), false, |options| {
        assert_eq!(options, DIFF_OPTIONS);
        Ok(raw.as_bytes().to_vec())
    })
    .unwrap();
    assert_eq!(patch.snapshot().unwrap().as_ref(), raw);
    assert!(patch.lines().all(|line| !patch.is_binary_summary(&line)));
}
