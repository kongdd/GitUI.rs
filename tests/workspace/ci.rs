use gitui_rs::git::github::actions::CiStatus;
use gpui::TestApp;

use super::*;

impl CiBadges {
    pub(in crate::workspace) fn seed_refresh_menu(&mut self, id: &str) -> Receiver<String> {
        let (sender, receiver) = async_channel::unbounded();
        self.refresh = Some(sender);
        self.record(id, Ok(Some(fixture_badge(CiStatus::Passed, false))), 0);
        receiver
    }
}

#[test]
fn visible_checks_follow_display_order_before_the_remaining_history() {
    let commits = ["a", "b", "c", "d"].map(|id| CiCommit {
        id: id.into(),
        is_head: id == "a",
        expires_at: None,
    });
    let mut queue = commits.iter().collect::<Vec<_>>();
    prioritize_visible(&mut queue, ["d", "unrelated", "b"].into_iter());
    assert_eq!(queue.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["d", "b", "a", "c"]);
}

#[test]
fn discovers_the_pushed_run_with_short_delays() {
    let mut app = TestApp::new();
    app.update(|cx| {
        let pending = CiSummary { status: CiStatus::Pending, pending: true, passed: 0, total: 1 };
        let mut answers = [CiChecks::Missing, CiChecks::Empty, CiChecks::Runs(pending)].into_iter();
        let mut delays = Vec::new();
        let status = cx.foreground_executor().block_test(wait_for_run(
            async || Ok(answers.next().unwrap()),
            async |delay: Duration| delays.push(delay.as_secs()),
        ));
        assert_eq!(status.unwrap(), CiChecks::Runs(pending));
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
                Ok(CiChecks::Empty)
            },
            async |_| {},
        ));
        assert_eq!(status.unwrap(), CiChecks::Empty);
        assert_eq!(requests, 4);
    });
}

#[test]
fn failed_checks_remain_visible_until_the_same_commit_recovers() {
    let mut ci = CiBadges::default();
    let failure = || Err(anyhow::anyhow!("GitHub Actions unavailable on mac"));
    assert!(ci.record("first", failure(), 0));
    assert_eq!(ci.issue().unwrap().message, "GitHub Actions unavailable on mac");
    assert!(!ci.record("first", failure(), 0));
    assert!(ci.record("second", Ok(Some(fixture_badge(CiStatus::Failed, false))), 0));
    assert!(ci.issue().is_some());
    assert!(ci.record("first", Ok(None), 0));
    assert!(ci.issue().is_none());
}

#[test]
fn a_failed_request_keeps_its_cached_badge_and_does_not_affect_other_commits() {
    let mut ci = CiBadges::default();
    let known = fixture_badge(CiStatus::Passed, false);
    assert!(ci.record("old", Ok(Some(known)), 0));
    assert!(ci.record("old", Err(anyhow::anyhow!("network error")), 0));
    assert!(!ci.issue().unwrap().desktop);
    assert_eq!(ci.get("old", 0).unwrap().summary.status, CiStatus::Passed);

    let new = fixture_badge(CiStatus::Failed, false);
    assert!(ci.record("new", Ok(Some(new)), 0));
    assert_eq!(ci.get("new", 0).unwrap().summary.status, CiStatus::Failed);
    assert!(ci.record("old", Ok(None), 0));
    assert!(ci.get("old", 0).is_none());
}

#[test]
fn expired_badges_stop_polling_even_when_checks_are_pending() {
    let mut ci = CiBadges::default();
    let mut failed_and_pending = fixture_badge(CiStatus::Failed, true);
    failed_and_pending.expires_at = Some(40);
    assert_eq!(ci.poll_at("commit", 0), None);
    assert!(ci.record("commit", Ok(Some(failed_and_pending)), 0));
    assert_eq!(ci.poll_at("commit", 0), Some(30));
    assert!(ci.record("commit", Err(anyhow::anyhow!("network error")), 30));
    assert_eq!(ci.poll_at("commit", 39), Some(60));
    assert_eq!(ci.poll_at("commit", 40), None);
}

#[test]
fn finished_checks_keep_polling_briefly_for_late_results() {
    let mut ci = CiBadges::default();
    let commits = [CiCommit { id: "commit".into(), is_head: true, expires_at: None }];
    ci.record("commit", Ok(Some(fixture_badge(CiStatus::Pending, true))), 0);
    assert!(ci.record("commit", Ok(Some(fixture_badge(CiStatus::Passed, false))), 30));

    for at in [60, 120, 240, 360] {
        let (due, next) = ci.poll_plan(&commits, at - 1);
        assert!(due.is_empty());
        assert_eq!(next, Some(at));
        assert_eq!(ci.poll_plan(&commits, at).0.len(), 1);

        if at == 120 {
            assert!(ci.record("commit", Err(anyhow::anyhow!("network error")), at));
            continue;
        }
        let mut completed = fixture_badge(CiStatus::Passed, false);
        completed.summary.passed = 3;
        completed.summary.total = 3;
        assert_eq!(ci.record("commit", Ok(Some(completed)), at), matches!(at, 60 | 240));
        let summary = ci.get("commit", at).unwrap().summary;
        assert_eq!((summary.passed, summary.total), (3, 3));
    }
    let (due, next) = ci.poll_plan(&commits, 360);
    assert!(due.is_empty());
    assert_eq!(next, None);
}

#[test]
fn already_finished_checks_are_polled_only_for_a_new_push() {
    let mut ci = CiBadges { pushed: Some("pushed".into()), ..Default::default() };
    ci.record("old", Ok(Some(fixture_badge(CiStatus::Passed, false))), 0);
    ci.record("pushed", Ok(Some(fixture_badge(CiStatus::Passed, false))), 0);
    ci.pushed = None;
    assert_eq!(ci.poll_at("old", 0), None);
    assert_eq!(ci.poll_at("pushed", 0), Some(30));
}

fn fixture_badge(status: CiStatus, pending: bool) -> CiBadge {
    let summary =
        CiSummary { status, pending, passed: usize::from(status == CiStatus::Passed), total: 1 };
    CiBadge { summary, url: String::new(), expires_at: None, poll: None }
}
