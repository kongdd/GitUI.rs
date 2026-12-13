use tempfile::tempdir;

use super::*;

const NOW: i64 = 100 * DAY;

#[test]
fn shares_one_file_without_mixing_repositories_or_branches() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let main = target("app", "main");
    let release = target("app", "release");
    let other = target("other", "main");
    for (target, status) in
        [(&main, CiStatus::Passed), (&release, CiStatus::Failed), (&other, CiStatus::Skipped)]
    {
        CiCache::update(&path, target, vec![terminal("abc", status)], NOW).unwrap();
        let cached = CiCache::load(&path, target).get("abc", NOW).unwrap();
        assert_eq!(Some(cached.summary), terminal("abc", status).1);
    }
    assert_eq!(
        CiCache::load(&path, &main).get("abc", NOW).unwrap().summary.status,
        CiStatus::Passed
    );
    assert_eq!(
        CiCache::load(&path, &release).get("abc", NOW).unwrap().summary.status,
        CiStatus::Failed
    );
    assert!(CiCache::load(&path, &target("app", "dev")).get("abc", NOW).is_none());

    let mut ssh = CiTarget { host: Some("alice@lab".into()), ..main };
    assert!(CiCache::load(&path, &ssh).get("abc", NOW).is_none());
    CiCache::update(&path, &ssh, vec![terminal("abc", CiStatus::Failed)], NOW).unwrap();
    ssh.host = Some("bob@lab".into());
    assert!(CiCache::load(&path, &ssh).get("abc", NOW).is_none());
}

#[test]
fn expires_freshness_after_a_day_and_prunes_old_entries_on_write() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let target = target("app", "main");
    CiCache::update(&path, &target, vec![terminal("abc", CiStatus::Passed)], NOW).unwrap();
    let cache = CiCache::load(&path, &target);
    assert!(cache.get("abc", NOW).unwrap().is_fresh(NOW + DAY - 1));
    assert!(!cache.get("abc", NOW + DAY).unwrap().is_fresh(NOW + DAY));
    assert!(cache.get("abc", NOW + RETENTION).is_none());

    CiCache::update(&path, &target, vec![terminal("def", CiStatus::Passed)], NOW + RETENTION)
        .unwrap();
    let cache = CiCache::load(&path, &target);
    assert!(cache.get("abc", NOW).is_none());
    assert!(cache.get("def", NOW + RETENTION).is_some());
}

#[test]
fn unfinished_or_missing_runs_invalidate_old_terminal_results() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let target = target("app", "main");
    let terminal_results =
        vec![terminal("abc", CiStatus::Failed), terminal("def", CiStatus::Passed)];
    CiCache::update(&path, &target, terminal_results, NOW).unwrap();
    let unfinished = CiSummary { status: CiStatus::Failed, pending: true, passed: 0, total: 2 };
    let results = vec![("abc".into(), Some(unfinished)), ("def".into(), None)];
    CiCache::update(&path, &target, results, NOW + 1).unwrap();
    let cache = CiCache::load(&path, &target);
    assert!(cache.get("abc", NOW + 1).is_none());
    assert!(cache.get("def", NOW + 1).is_none());
}

#[test]
fn malformed_cache_is_rebuilt_from_new_results() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let target = target("app", "main");
    std::fs::write(&path, b"{").unwrap();
    assert!(CiCache::load(&path, &target).get("abc", NOW).is_none());
    CiCache::update(&path, &target, vec![terminal("abc", CiStatus::Passed)], NOW).unwrap();
    assert_eq!(
        CiCache::load(&path, &target).get("abc", NOW).unwrap().summary.status,
        CiStatus::Passed
    );
}

#[test]
fn legacy_records_without_counts_are_cache_misses() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let target = target("app", "main");
    let old = serde_json::json!({"https://github.com/owner/app": {
        "main": {"abc": {"status": "passed", "checked_at": NOW}}
    }});
    std::fs::write(&path, old.to_string()).unwrap();
    assert!(CiCache::load(&path, &target).get("abc", NOW).is_none());
}

fn target(repo: &str, branch: &str) -> CiTarget {
    CiTarget { host: None, url: format!("https://github.com/owner/{repo}"), branch: branch.into() }
}

fn terminal(id: &str, status: CiStatus) -> (String, Option<CiSummary>) {
    let passed = usize::from(status == CiStatus::Passed);
    (id.into(), Some(CiSummary { status, pending: false, passed, total: 1 }))
}
