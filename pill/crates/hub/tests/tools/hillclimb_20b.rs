//! Hill-Climb Wave 20B: `job_output` and `reply_formats` are sent in fewer
//! bytes than before it, and `reply_formats` takes only what it names.
//!
//! Run with `cargo test -p pill-hub --test tools hillclimb_20b -- --nocapture`.

use pill_hub::tools::read_tools;
use pill_proto::wire::ToolSpec;
use serde_json::json;

/// What the model is sent of one tool: its name, description and input.
fn sent(tool: &ToolSpec) -> usize {
    serde_json::to_vec(&json!({ "name": tool.name, "description": tool.description, "input": tool.input })).unwrap().len()
}

/// Each tool as sent before Wave 20B, measured by this test on `cea4f81082`
/// (`job_01MAQAYATBKY7RK8EHEATCJ82G`).
const BEFORE: &[(&str, usize)] = &[("job_output", 1_341), ("reply_formats", 360)];

#[test]
fn wave_20b_tools_are_sent_in_fewer_bytes() {
    let tools: Vec<ToolSpec> = read_tools(None).into_iter().map(|(tool, _)| tool).collect();
    let find = |name: &str| tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("`{name}` is no tool"));
    for (name, before) in BEFORE {
        eprintln!("WAVE20B {name}: sent {} B, was {before} B", sent(find(name)));
    }
    eprintln!("WAVE20B {}", serde_json::to_string(find("reply_formats")).unwrap());
    eprintln!("WAVE20B {}", serde_json::to_string(find("job_output")).unwrap());
    for (name, before) in BEFORE {
        assert!(sent(find(name)) < *before, "`{name}` is {} B as sent, no less than the {before} B it was", sent(find(name)));
    }
}
