use tempfile::tempdir;

use super::*;

const NOW: i64 = 1_700_000_000;

#[test]
fn shares_commits_across_branches_but_not_repositories_or_hosts() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let main = target("app", "main");
    let release = target("app", "release");
    let other = target("other", "main");
    CiCache::update(&path, &main, vec![terminal("abc", CiStatus::Passed)], NOW).unwrap();
    let cached = CiCacheFile::load(&path).take(&release).get("abc", false, NOW).unwrap();
    assert_eq!(cached.summary, terminal("abc", CiStatus::Passed).1.summary());
    assert!(CiCacheFile::load(&path).take(&other).get("abc", false, NOW).is_none());
    assert!(CiCacheFile::load(&path).take(&release).get("def", false, NOW).is_none());

    let mut ssh = CiTarget { host: Some("alice@lab".into()), ..main };
    assert!(CiCacheFile::load(&path).take(&ssh).get("abc", false, NOW).is_none());
    CiCache::update(&path, &ssh, vec![terminal("abc", CiStatus::Failed)], NOW).unwrap();
    ssh.host = Some("bob@lab".into());
    assert!(CiCacheFile::load(&path).take(&ssh).get("abc", false, NOW).is_none());
}

#[test]
fn keeps_completed_and_empty_history_across_writes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let main = target("app", "main");
    let history = vec![
        terminal("a", CiStatus::Passed),
        ("b".into(), CiChecks::Empty),
        ("c".into(), CiChecks::Empty),
        terminal("d", CiStatus::Failed),
    ];
    CiCache::update(&path, &main, history.clone(), NOW).unwrap();
    let later = NOW + 365 * 86_400;
    CiCache::update(&path, &main, vec![terminal("e", CiStatus::Skipped)], later).unwrap();
    let cache = CiCacheFile::load(&path).take(&main);
    for (id, checks) in history {
        assert_eq!(cache.get(&id, false, later).unwrap().summary, checks.summary());
    }
    assert!(cache.get("a", true, later).is_some());
    assert!(cache.get("d", true, later).is_some());
    assert!(cache.get("c", true, later).is_none());
}

#[test]
fn pending_invalidates_and_only_empty_head_expires_after_two_minutes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let target = target("app", "main");
    let terminal_results =
        vec![terminal("abc", CiStatus::Failed), terminal("def", CiStatus::Passed)];
    CiCache::update(&path, &target, terminal_results, NOW).unwrap();
    let unfinished = CiSummary { status: CiStatus::Failed, pending: true, passed: 0, total: 2 };
    let results = vec![("abc".into(), CiChecks::Runs(unfinished)), ("def".into(), CiChecks::Empty)];
    CiCache::update(&path, &target, results, NOW + 1).unwrap();
    let cache = CiCacheFile::load(&path).take(&target);
    assert!(cache.get("abc", false, NOW + 1).is_none());
    assert!(cache.get("def", true, NOW + 120).unwrap().summary.is_none());
    assert!(cache.get("def", true, NOW + 121).is_none());
    assert!(cache.get("def", false, NOW + 121).unwrap().summary.is_none());
}

#[test]
fn missing_commits_and_unverified_legacy_empty_entries_are_not_cache_hits() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let main = target("app", "main");
    let old = serde_json::json!({"https://github.com/owner/app": {
        "old": {"summary": null, "checked_at": NOW}
    }});
    std::fs::write(&path, old.to_string()).unwrap();
    CiCache::update(&path, &main, vec![("abc".into(), CiChecks::Empty)], NOW).unwrap();
    CiCache::update(&path, &main, vec![("abc".into(), CiChecks::Missing)], NOW + 1).unwrap();
    let cache = CiCacheFile::load(&path).take(&main);
    assert!(cache.get("old", false, NOW + 1).is_none());
    assert!(cache.get("abc", false, NOW + 1).is_none());
}

#[test]
fn malformed_cache_is_rebuilt_from_new_results() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("ci-cache.json");
    let target = target("app", "main");
    std::fs::write(&path, b"{").unwrap();
    assert!(CiCacheFile::load(&path).take(&target).get("abc", false, NOW).is_none());
    CiCache::update(&path, &target, vec![terminal("abc", CiStatus::Passed)], NOW).unwrap();
    assert_eq!(
        CiCacheFile::load(&path).take(&target).get("abc", false, NOW).unwrap().summary,
        terminal("abc", CiStatus::Passed).1.summary()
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
    assert!(CiCacheFile::load(&path).take(&target).get("abc", false, NOW).is_none());
}

fn target(repo: &str, branch: &str) -> CiTarget {
    CiTarget { host: None, url: format!("https://github.com/owner/{repo}"), branch: branch.into() }
}

fn terminal(id: &str, status: CiStatus) -> (String, CiChecks) {
    let passed = usize::from(status == CiStatus::Passed);
    (id.into(), CiChecks::Runs(CiSummary { status, pending: false, passed, total: 1 }))
}
