use gitui_rs::git::github::actions::CiStatus;
use gpui::TestApp;

use super::*;

#[test]
fn discovers_the_pushed_run_with_short_delays() {
    let mut app = TestApp::new();
    app.update(|cx| {
        let pending = CiSummary { status: CiStatus::Pending, pending: true, passed: 0, total: 1 };
        let mut answers = [None, None, Some(pending)].into_iter();
        let mut delays = Vec::new();
        let status = cx.foreground_executor().block_test(wait_for_run(
            async || Ok(answers.next().unwrap()),
            async |delay: Duration| delays.push(delay.as_secs()),
        ));
        assert_eq!(status.unwrap(), Some(pending));
        assert_eq!(delays, [2, 4]);
    });
}

#[test]
fn stops_retrying_when_the_pushed_commit_has_no_workflows() {
    let mut app = TestApp::new();
    app.update(|cx| {
        let mut requests = 0;
        let status = cx.foreground_executor().block_test(wait_for_run(
            async || {
                requests += 1;
                Ok(None)
            },
            async |_| {},
        ));
        assert_eq!(status.unwrap(), None);
        assert_eq!(requests, 4);
    });
}

#[test]
fn a_failed_request_keeps_its_cached_badge_and_does_not_affect_other_commits() {
    let mut ci = CiBadges::default();
    let known = fixture_badge(CiStatus::Passed, false);
    assert!(ci.record("old", Ok(Some(known))));
    assert!(!ci.record("old", Err(anyhow::anyhow!("network error"))));
    assert_eq!(ci.get("old", 0).unwrap().summary.status, CiStatus::Passed);

    let new = fixture_badge(CiStatus::Failed, false);
    assert!(ci.record("new", Ok(Some(new))));
    assert_eq!(ci.get("new", 0).unwrap().summary.status, CiStatus::Failed);
    assert!(ci.record("old", Ok(None)));
    assert!(ci.get("old", 0).is_none());
}

#[test]
fn only_unexpired_commits_with_unfinished_workflows_keep_polling() {
    let mut ci = CiBadges::default();
    let mut failed_and_pending = fixture_badge(CiStatus::Failed, true);
    failed_and_pending.expires_at = Some(10);
    assert!(!ci.pending("commit", 0));
    assert!(ci.record("commit", Ok(Some(failed_and_pending))));
    assert!(ci.pending("commit", 9));
    assert!(!ci.pending("commit", 10));

    assert!(!ci.record("commit", Err(anyhow::anyhow!("network error"))));
    assert!(ci.pending("commit", 9));
    assert!(ci.record("commit", Ok(Some(fixture_badge(CiStatus::Failed, false)))));
    assert!(!ci.pending("commit", 9));
}

fn fixture_badge(status: CiStatus, pending: bool) -> CiBadge {
    let summary =
        CiSummary { status, pending, passed: usize::from(status == CiStatus::Passed), total: 1 };
    CiBadge { summary, url: String::new(), expires_at: None }
}
