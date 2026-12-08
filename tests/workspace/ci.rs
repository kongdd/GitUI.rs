use gpui::TestApp;

use super::*;

#[test]
fn waits_for_the_pushed_run_without_continuing_after_it_appears() {
    let mut app = TestApp::new();
    app.update(|cx| {
        let mut answers = [None, None, Some(CiStatus::Pending)].into_iter();
        let mut delays = Vec::new();
        let status = cx.foreground_executor().block_test(wait_for_run(
            async || Ok(answers.next().unwrap()),
            async |delay: Duration| delays.push(delay.as_secs()),
        ));
        assert_eq!(status.unwrap(), Some(CiStatus::Pending));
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
    let known = CiBadge { status: CiStatus::Passed, url: "old".into(), expires_at: None };
    assert!(ci.record("old", Ok(Some(known))));
    assert!(!ci.record("old", Err(anyhow::anyhow!("network error"))));
    assert_eq!(ci.get("old", 0).unwrap().status, CiStatus::Passed);

    let new = CiBadge { status: CiStatus::Failed, url: "new".into(), expires_at: None };
    assert!(ci.record("new", Ok(Some(new))));
    assert_eq!(ci.get("new", 0).unwrap().status, CiStatus::Failed);
    assert!(ci.record("old", Ok(None)));
    assert!(ci.get("old", 0).is_none());
}
