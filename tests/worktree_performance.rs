use std::{collections::HashSet, fs, path::Path, process::Command, time::Instant};

use gitui_rs::git::Repository;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(root)
        .args(["-c", "core.hooksPath=.git/no-hooks"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

#[test]
#[ignore = "run with cargo test --release --test worktree_performance -- --ignored --nocapture"]
fn refresh_200_linked_worktrees() {
    const LINKED: usize = 200;
    const SAMPLES: usize = 50;

    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main");
    fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q", "--template=", "-b", "main"]);
    git(
        &main,
        &[
            "-c",
            "user.name=Worktree Benchmark",
            "-c",
            "user.email=benchmark@example.test",
            "commit",
            "-q",
            "--allow-empty",
            "--no-gpg-sign",
            "-m",
            "initial",
        ],
    );
    for i in 0..LINKED {
        git(&main, &["worktree", "add", "-q", "--detach", &format!("../wt-{i:03}"), "HEAD"]);
    }

    let repo = Repository::open(&main).unwrap();
    let head = repo.head_id().unwrap().unwrap();
    let warm = repo.worktrees().unwrap();
    assert_eq!(warm.entries.len(), LINKED + 1);
    assert_eq!(warm.entries.iter().filter(|entry| entry.main).count(), 1);
    assert!(warm.entries.iter().any(|entry| entry.main && entry.path == repo.root()));
    assert!(
        warm.entries.iter().all(|entry| entry.available && entry.head.as_deref() == Some(&head))
    );
    assert_eq!(
        warm.entries.iter().map(|entry| &entry.path).collect::<HashSet<_>>().len(),
        LINKED + 1
    );

    let mut samples = [std::time::Duration::ZERO; SAMPLES];
    for sample in &mut samples {
        let start = Instant::now();
        let refreshed = repo.worktrees().unwrap();
        *sample = start.elapsed();
        assert_eq!(refreshed, warm);
    }
    samples.sort_unstable();
    let percentile_ms = |p: usize| samples[(p * SAMPLES).div_ceil(100) - 1].as_secs_f64() * 1_000.0;
    println!(
        "Repository::worktrees(): {} worktrees ({LINKED} linked), {SAMPLES} warm samples, p50={:.2} ms, p95={:.2} ms",
        warm.entries.len(),
        percentile_ms(50),
        percentile_ms(95),
    );
}
