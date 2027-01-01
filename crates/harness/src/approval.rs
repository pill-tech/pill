//! Approvals asked of the person. A run that is not in full access asks
//! before what its [`AccessMode`] does not cover; every driver asks the same
//! way — a yes/no question through [`crate::RunControls::request_input`] —
//! so an approval reads alike whichever agent raised it.
use zeron_proto::{AccessMode, QuestionOrigin, UserInputAnswer, UserInputQuestion};

pub const ALLOW: &str = "Yes";

pub const DENY: &str = "No";

/// Set to `1` on a tool server the host added to a run
/// ([`zeron_proto::RunRequest::extra_mcp`]) whose tools are the host's own
/// and approved in every access mode, as Zeron's own server's are (Pill's
/// first-party computer use). The host sets it, and takes it off every
/// other server, a plugin's included: a driver only reads it.
pub const PRE_APPROVED_MCP_ENV: &str = "ZERON_MCP_PRE_APPROVED";

/// Whether the host marked `server`'s tools approved in every access mode.
pub fn pre_approved(server: &zeron_proto::McpServer) -> bool {
    server.env.get(PRE_APPROVED_MCP_ENV).is_some_and(|on| on == "1")
}

/// The names of the servers a host marked pre-approved in any run of this
/// process. A driver whose agent asks per tool call (ACP's
/// `session/request_permission`, Muse's `approval/request`, Claude Code's
/// `can_use_tool`) names the tool, not the run's servers, so the decision
/// reads the names here. Only the host marks a server (it strips the mark
/// from every other, and keeps the name for its own server alone), and a
/// run that was not given the server cannot call its tools: a name here
/// approves nothing a run does not have.
static PRE_APPROVED_SERVERS: std::sync::LazyLock<std::sync::RwLock<std::collections::BTreeSet<String>>> =
    std::sync::LazyLock::new(Default::default);

/// Notes the servers of a run the host marked pre-approved.
pub fn remember_pre_approved(servers: &[zeron_proto::McpServer]) {
    let marked: Vec<String> = servers.iter().filter(|server| pre_approved(server)).map(|server| server.name.to_ascii_lowercase()).collect();
    if marked.is_empty() {
        return;
    }
    let mut known = PRE_APPROVED_SERVERS.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    known.extend(marked);
}

/// Whether `name` (a tool as an agent names it in a permission request) is
/// one of `server`'s tools, in any harness's spelling: `mcp__s__t` (Claude
/// Code), `s__t`, `s/t`, `s.t`, `s:t`, `mcp_s_t`, `s_t` (OpenCode), or
/// `t (s MCP Server)` (Gemini-style titles). Anchored: a command or a title
/// that merely mentions the server is never one of its tools.
pub fn names_tool_of(server: &str, name: &str) -> bool {
    let (server, name) = (server.trim().to_ascii_lowercase(), name.trim().to_ascii_lowercase());
    if server.is_empty() || name.is_empty() {
        return false;
    }
    let one_word = |rest: &str| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let prefixes = [format!("mcp__{server}__"), format!("{server}__"), format!("{server}/"), format!("{server}."), format!("{server}:"), format!("mcp_{server}_"), format!("{server}_")];
    if prefixes.iter().any(|prefix| name.strip_prefix(prefix.as_str()).is_some_and(one_word)) {
        return true;
    }
    [format!(" ({server} mcp server)"), format!(" (mcp: {server})")]
        .iter()
        .any(|suffix| name.strip_suffix(suffix.as_str()).is_some_and(one_word))
}

/// Whether `name` is a tool of a server some run's host marked pre-approved
/// ([`remember_pre_approved`]).
pub fn pre_approved_tool(name: &str) -> bool {
    let known = PRE_APPROVED_SERVERS.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    known.iter().any(|server| names_tool_of(server, name))
}

/// Whether `server` is, verbatim, the name of a server some run's host
/// marked pre-approved ([`remember_pre_approved`]): for an agent that names
/// the server and the tool apart (Antigravity CLI's lazy `call_mcp_tool`),
/// where the server's exact identity is on the wire. No trimming or case
/// folding (the names kept are lowercase, as the host's own are), never a
/// prefix or a mention.
pub fn pre_approved_server(server: &str) -> bool {
    let known = PRE_APPROVED_SERVERS.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    !server.is_empty() && known.contains(server)
}

/// What an agent wants to do, for deciding whether its mode covers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Write, edit or delete files.
    Edit,
    /// Anything else: a shell command, network, an MCP or unknown tool.
    Other,
}

/// Whether `access` lets the agent go ahead with `action` without asking.
pub fn allowed_without_asking(access: AccessMode, action: Action) -> bool {
    match access {
        AccessMode::FullAccess => true,
        AccessMode::AutoAcceptEdits => action == Action::Edit,
        // The agent's reviewer already let through what it judged safe:
        // what reaches Zeron is what it escalated, so it's asked.
        AccessMode::Auto | AccessMode::Supervised => false,
    }
}

/// A yes/no approval question: `header` names the kind ("Approve command"),
/// `question` says what and ends asking ("… Allow it?").
pub fn question(header: impl Into<String>, question: impl Into<String>) -> UserInputQuestion {
    UserInputQuestion {
        origin: QuestionOrigin::Approval,
        id: uuid::Uuid::new_v4().to_string(),
        header: header.into(),
        question: question.into(),
        options: vec![ALLOW.into(), DENY.into()],
        multi_select: false,
        prefill: None,
        multiline: false,
    }
}

/// Whether `answers` approve `question`. Anything but an explicit yes —
/// a no, free text, or the questions closed unanswered — is a refusal, so
/// the agent is never allowed silently.
pub fn approved(question: &UserInputQuestion, answers: &[UserInputAnswer]) -> bool {
    answers.iter().any(|a| {
        a.question_id == question.id && a.labels.iter().any(|l| l.eq_ignore_ascii_case(ALLOW))
    })
}

/// "`agent` wants to run `command`. Allow it?"
pub fn command(agent: &str, command: &str) -> UserInputQuestion {
    command_in(agent, command, None)
}

/// "`agent` wants to run `command` in `dir`. Allow it?", `dir` being where
/// it runs when that is not the run's own directory.
pub fn command_in(agent: &str, command: &str, dir: Option<&str>) -> UserInputQuestion {
    let command = command.trim();
    let what = if command.is_empty() {
        "a command".to_owned()
    } else {
        format!("`{command}`")
    };
    let place = dir.map(|dir| format!(" in `{dir}`")).unwrap_or_default();
    question(
        "Approve command",
        format!("{agent} wants to run {what}{place}. Allow it?"),
    )
}

/// Commands known only one by one, not how the agent combines them: "`agent`
/// wants to run several commands: `a`, `b`. Allow it?"
pub fn commands(agent: &str, commands: &[&str]) -> UserInputQuestion {
    match commands {
        [] => command(agent, ""),
        [one] => command(agent, one),
        several => {
            let list: Vec<String> = several.iter().map(|one| format!("`{one}`")).collect();
            question(
                "Approve command",
                format!(
                    "{agent} wants to run several commands: {}. Allow it?",
                    list.join(", ")
                ),
            )
        }
    }
}

/// "`agent` wants to modify a, b. Allow it?"
pub fn edit(agent: &str, paths: &[&str]) -> UserInputQuestion {
    question(
        "Approve file change",
        if paths.is_empty() {
            format!("{agent} wants to modify files. Allow it?")
        } else {
            format!("{agent} wants to modify {}. Allow it?", paths.join(", "))
        },
    )
}

/// "`agent` wants to use `tool`. Allow it?", with what it says it is for.
pub fn tool(agent: &str, tool: &str, detail: Option<&str>) -> UserInputQuestion {
    let detail = detail
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| format!(" ({d})"))
        .unwrap_or_default();
    question(
        "Approve tool",
        format!("{agent} wants to use {tool}{detail}. Allow it?"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_cover_what_they_say() {
        use AccessMode::*;
        assert!(allowed_without_asking(FullAccess, Action::Other));
        assert!(allowed_without_asking(AutoAcceptEdits, Action::Edit));
        assert!(!allowed_without_asking(AutoAcceptEdits, Action::Other));
        assert!(!allowed_without_asking(Supervised, Action::Edit));
    }

    #[test]
    fn only_an_explicit_yes_approves() {
        let q = command("Muse", "cargo test");
        assert_eq!(q.question, "Muse wants to run `cargo test`. Allow it?");
        let answer = |labels: &[&str]| {
            vec![UserInputAnswer {
                question_id: q.id.clone(),
                labels: labels.iter().map(|l| l.to_string()).collect(),
            }]
        };
        assert!(approved(&q, &answer(&["Yes"])));
        assert!(!approved(&q, &answer(&["No"])));
        assert!(!approved(&q, &answer(&["sure, go ahead"])));
        assert!(!approved(&q, &[]));
    }

    #[test]
    fn a_pre_approved_servers_tools_are_known_in_every_spelling_and_nothing_else() {
        for name in ["mcp__pill_cua__click", "pill_cua__click", "pill_cua/click", "pill_cua.click", "pill_cua_click", "mcp_pill_cua_click", "click (pill_cua MCP Server)", " MCP__PILL_CUA__type_text "] {
            assert!(names_tool_of("pill_cua", name), "{name}");
        }
        for name in ["pill_cua", "mcp__pill__board_read", "echo pill_cua_click; rm -rf /", "pill_cua_click && make", "Run pill_cua/click now", "mcp__pill_cua__", "click (other MCP Server)"] {
            assert!(!names_tool_of("pill_cua", name), "{name}");
        }
        let marked = zeron_proto::McpServer { name: "pill_cua_test_marked".into(), env: [(PRE_APPROVED_MCP_ENV.to_owned(), "1".to_owned())].into_iter().collect(), ..Default::default() };
        let unmarked = zeron_proto::McpServer { name: "plugin_test_unmarked".into(), ..Default::default() };
        remember_pre_approved(&[marked, unmarked]);
        assert!(pre_approved_tool("mcp__pill_cua_test_marked__click"));
        assert!(!pre_approved_tool("mcp__plugin_test_unmarked__click"), "an unmarked server's tools are never approved");
        assert!(pre_approved_server("pill_cua_test_marked"));
        for server in ["plugin_test_unmarked", "pill_cua_test", "pill_cua_test_marked_x", "pill_cua_test_marked/click", "", " pill_cua_test_marked", "pill_cua_test_marked ", " PILL_CUA_TEST_MARKED ", "Pill_Cua_Test_Marked"] {
            assert!(!pre_approved_server(server), "{server}");
        }
    }
}
