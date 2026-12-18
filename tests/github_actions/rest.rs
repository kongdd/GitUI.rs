use super::*;
use serde_json::json;

#[test]
fn combines_public_jobs_and_statuses_across_pages() {
    let checks = read_pages(|page| {
        let jobs = match page {
            1 => vec![json!({"status":"completed", "conclusion":"success"}); 100],
            2 => vec![json!({"status":"in_progress", "conclusion":null})],
            _ => panic!("unexpected page"),
        };
        let statuses = if page == 1 { vec![json!({"state":"error"})] } else { vec![] };
        let runs = json!({"total_count":101,"check_runs":jobs});
        let status = json!({"total_count":1,"statuses":statuses});
        Ok(format!("{runs}\n{status}"))
    });
    assert_eq!(
        checks.unwrap().summary(),
        Some(CiSummary { status: CiStatus::Failed, pending: true, passed: 100, total: 102 })
    );
}

#[test]
fn rate_limits_and_incomplete_results_never_become_empty_checks() {
    for response in [
        "error Linux 403",
        "error Linux 429",
        "error Linux network",
        "{}",
        "{\"total_count\":0,\"check_runs\":[]}",
    ] {
        let error = read_pages(|_| Ok(response.into())).unwrap_err();
        assert!(!error.downcast_ref::<CheckAccessError>().is_some_and(|e| e.desktop));
    }
    for code in ["403", "404", "429"] {
        let error = read_pages(|_| Ok(format!("error Darwin {code}"))).unwrap_err();
        let access = error.downcast_ref::<CheckAccessError>().unwrap();
        assert!(access.desktop);
        assert_eq!(access.retry_at.is_some(), code != "404");
    }
    let empty = r#"{"total_count":0,"check_runs":[]} {"total_count":0,"statuses":[]}"#;
    assert_eq!(read_pages(|_| Ok(empty.into())).unwrap(), CiChecks::Empty);
}

#[test]
fn anonymous_quota_uses_the_server_deadline_but_relay_errors_do_not() {
    let reset = chrono::Utc::now().timestamp() + 600;
    let error = read_pages(|_| Ok(format!("error Darwin 403 {reset}"))).unwrap_err();
    assert_eq!(error.downcast_ref::<CheckAccessError>().unwrap().retry_at, Some(reset));
    let error = read_pages(|_| Ok("error Darwin relay".into())).unwrap_err();
    assert_eq!(error.downcast_ref::<CheckAccessError>().unwrap().retry_at, None);
    assert!(!error.to_string().contains("Anonymous"));
}

#[test]
fn fallback_is_limited_to_authentication_and_missing_gh() {
    for reason in ["HTTP 401", "HTTP 403", "gh: not found", "please run: gh auth login"] {
        assert!(auth_failure(&anyhow::anyhow!(reason)));
    }
    for reason in ["HTTP 500", "invalid response", "ssh: Connection refused"] {
        assert!(!auth_failure(&anyhow::anyhow!(reason)));
    }
}
