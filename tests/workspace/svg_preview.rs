use std::{fs, process::Command};

use tempfile::tempdir;

use crate::workspace::{
    Page,
    tests::{inspect, open_workspace, repository, update},
};

use super::{FilePreview, decode_svg};

const PLOT: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 3 1">
  <g class="svglite">
    <defs>
      <style>.svglite path { fill: none }</style>
      <symbol id="logo" viewBox="0 0 1 1">
        <defs>
          <linearGradient id="blue">
            <stop offset="0" stop-color="#0000ff"/>
            <stop offset="1" stop-color="#0000ff"/>
          </linearGradient>
        </defs>
        <path d="M0 0H1V1H0Z" fill="url(#blue)"/>
      </symbol>
    </defs>
    <use xlink:href="#logo" width="1" height="1"/>
    <path d="M1 0H2V1H1Z" fill="red"/>
    <rect x="2" width="1" height="1" fill="#00ff00"/>
  </g>
</svg>"##;

#[test]
fn svg_preview_isolates_svglite_symbols_from_plot_styles() {
    let image = decode_svg(PLOT.as_bytes()).unwrap();
    assert_eq!(image.size(0), gpui::size(192.into(), 64.into()));
    let bytes = image.as_bytes(0).unwrap();
    let pixel = |x: usize| &bytes[(32 * 192 + x) * 4..][..4];
    assert_eq!(pixel(32), &[255, 0, 0, 255]); // Gradient in the referenced symbol.
    assert_eq!(pixel(96), &[0, 0, 0, 0]); // The path in the plot still obeys CSS.
    assert_eq!(pixel(160), &[0, 255, 0, 255]);
}

#[test]
fn svg_preview_preserves_non_svglite_styles() {
    let svg = PLOT.replace("svglite", "custom");
    let image = decode_svg(svg.as_bytes()).unwrap();
    let bytes = image.as_bytes(0).unwrap();
    assert_eq!(&bytes[(32 * 192 + 32) * 4..][..4], &[0, 0, 0, 0]);
}

#[test]
fn svg_preview_in_history_uses_both_commit_versions() {
    let dir = tempdir().unwrap();
    let repo = repository(&dir.path().join("repo"));
    let path = repo.join("icon.svg");
    let write = |color: &str| {
        fs::write(
            &path,
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect width="1" height="1" fill="{color}"/></svg>"#
            ),
        )
        .unwrap();
    };
    let commit = |message| {
        for args in [["add", "-A", "--"], ["commit", "-qm", message]] {
            let out = Command::new("git").current_dir(&repo).args(args).output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        }
    };
    write("red");
    commit("add icon");
    write("lime");
    commit("edit icon");
    fs::remove_file(&path).unwrap();
    commit("delete icon");
    write("blue");

    let (app, mut window) = open_workspace(dir.path(), vec![repo]);
    let (red, green) = (Some([0, 0, 255, 255]), Some([0, 255, 0, 255]));
    for (page, expected) in [
        (Page::Commit(0), [green, None]),
        (Page::Commit(1), [red, green]),
        (Page::Commit(2), [None, red]),
        (Page::Compare { base: 2, head: 0 }, [red, None]),
    ] {
        update(&mut window, |this, window, cx| this.navigate(page, window, cx));
        app.run_until_parked();
        inspect(&window, |this, _| {
            let tree = &this.tab().unwrap().tree;
            assert!(tree.page == page);
            let mut settings = this.settings.clone();
            settings.show_svg_code = false;
            assert!(!tree.show_patch(0, &settings));
            settings.show_svg_code = true;
            assert!(tree.show_patch(0, &settings));
            let FilePreview::Image { before, after, deleted, patch: Some(patch) } =
                tree.preview_job(0)().unwrap()
            else {
                panic!("expected a committed image and its text diff");
            };
            let colors: [Option<[u8; 4]>; 2] = [before, after].map(|image| {
                image.map(|image| image.as_bytes(0).unwrap()[..4].try_into().unwrap())
            });
            assert_eq!(colors, expected);
            assert_eq!(deleted, expected[1].is_none());
            assert!(patch.text().contains("<rect"));
        });
    }
}
