use super::*;

#[test]
fn a_jobs_shutdown_reasons_say_why_and_are_known_again() {
    let why = "the node is restarting on version 0.1.1-redpill.40";
    assert_eq!(job_stopping_reason(why), format!("{JOB_STOPPING_PREFIX}: {why}"));
    assert_eq!(job_stopped_reason(&format!("  {why}\n")), format!("{JOB_STOPPED_MID_RUN_PREFIX}: {why}"));
    assert_eq!(job_stopping_reason(" "), JOB_STOPPING_PREFIX);
    assert_eq!(job_stopped_reason(""), JOB_STOPPED_MID_RUN_PREFIX);
    let drain = "draining for 0.1.1-redpill.40 (waiting on 1 active turn, 0 jobs; up to ~6m left; check record_rows nodes)";
    assert_eq!(job_draining_reason(drain), format!("{JOB_DRAINING_REFUSED}: {drain}"));
    // Said alone, it is what a node that says no detail says.
    assert_eq!(job_draining_reason(""), "The machine is restarting for an update; retry once it is back");
    for known in [job_draining_reason(drain), job_draining_reason(""), job_stopping_reason(why), job_stopping_reason(""), job_stopped_reason(why), job_stopped_reason("")] {
        assert!(is_node_shutdown_job_failure(&known), "{known}");
        assert_eq!(is_node_stopping_job_failure(&known), !known.starts_with(JOB_DRAINING_REFUSED), "one that drains may be called off: {known}");
    }
    for other in [
        "",
        "Its machine is away",
        "The command couldn't be started",
        "unpacking it exited 1: no room",
        "The machine stopped while the command was running.",
        "The machine stopped while the command was runningX",
        "The machine was stopping, so the command never ran but",
        "The machine is restarting for an update; retry once it is backX",
        "The machine is restarting for an update; retry once it is back:more",
        "note: The machine is restarting for an update; retry once it is back",
        "note: The machine stopped while the command was running",
    ] {
        assert!(!is_node_shutdown_job_failure(other) && !is_node_stopping_job_failure(other), "{other}");
    }
}
