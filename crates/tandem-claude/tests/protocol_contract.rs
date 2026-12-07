//! The Rust end of wire protocol v1 agrees with the reference conversation the Node helper
//! is tested against (`helper/test/fixtures/contract.jsonl`).

use serde_json::{Value, json};
use tandem_claude::protocol::{
    self, Event, Incoming, Job, JobKind, Outgoing, ProgressState, SubagentKind, WireLimit,
    WorkflowAgent, WorkflowPhase, WorkflowProgress,
};
use tandem_core::chat::ToolDetail;

const CONTRACT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/helper/test/fixtures/contract.jsonl"
));

/// The fixture's `<ms>` placeholder, which stands for any epoch time in milliseconds.
const TIME: i64 = 1_795_029_954_484;

/// `value` with every `"<ms>"` placeholder replaced by `TIME`.
fn with_times(value: Value) -> Value {
    match value {
        Value::String(text) if text == "<ms>" => json!(TIME),
        Value::Array(items) => Value::Array(items.into_iter().map(with_times).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| (key, with_times(value)))
                .collect(),
        ),
        other => other,
    }
}

fn frames(direction: &str) -> Vec<Value> {
    CONTRACT
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str::<Value>(line).expect("fixture line is JSON"))
        .filter(|entry| entry["dir"] == direction)
        .map(|entry| with_times(entry["frame"].clone()))
        .collect()
}

#[test]
fn every_helper_frame_decodes_to_a_known_frame() {
    let frames = frames("from_helper");
    assert!(
        frames.len() > 20,
        "the fixture covers the whole conversation"
    );
    for frame in frames {
        let line = serde_json::to_vec(&frame).unwrap();
        let decoded = protocol::decode(&line)
            .unwrap_or_else(|error| panic!("{frame} does not decode: {error}"));
        assert!(
            !matches!(decoded, Incoming::Event(Event::Unknown)),
            "{frame} decodes to an unknown event"
        );
    }
}

#[test]
fn every_tandem_frame_round_trips_through_outgoing() {
    let frames = frames("to_helper");
    assert!(
        frames.len() >= 10,
        "the fixture covers the whole conversation"
    );
    for frame in frames {
        let outgoing: Outgoing = serde_json::from_value(frame.clone())
            .unwrap_or_else(|error| panic!("{frame} is not an Outgoing frame: {error}"));
        let mut expected = frame.clone();
        expected.as_object_mut().unwrap().remove("v");
        assert_eq!(serde_json::to_value(&outgoing).unwrap(), expected);
    }
}

#[test]
fn the_fixture_asks_for_fresh_usage() {
    assert!(
        frames("to_helper")
            .iter()
            .any(|frame| frame["type"] == "refresh_usage"),
        "the fixture sends refresh_usage"
    );
}

#[test]
fn the_fixture_sets_the_standing_rules() {
    let sent = frames("to_helper");
    assert!(
        sent.iter().any(|frame| frame["type"] == "set_standing"
            && frame["policy"].is_string()
            && frame["permission_mode"].is_string()),
        "the fixture sends set_standing with a policy and a permission mode"
    );
    let open = sent
        .iter()
        .find(|frame| frame["type"] == "open_session")
        .expect("the fixture sends open_session");
    assert!(
        open["policy"].is_string(),
        "open_session has a policy: {open}"
    );
    assert!(
        frames("from_helper").iter().any(|frame| matches!(
            protocol::decode(&serde_json::to_vec(frame).unwrap()).unwrap(),
            Incoming::Reply {
                id: 19,
                ok: true,
                ..
            }
        )),
        "the set_standing reply is ok"
    );
}

#[test]
fn a_steer_without_a_running_turn_is_refused_with_no_turn() {
    assert!(
        frames("to_helper")
            .iter()
            .any(|frame| frame["type"] == "steer"),
        "the fixture sends steer"
    );
    let error = frames("from_helper")
        .iter()
        .find_map(
            |frame| match protocol::decode(&serde_json::to_vec(frame).unwrap()).unwrap() {
                Incoming::Reply {
                    id: 18,
                    ok: false,
                    error,
                    ..
                } => error,
                _ => None,
            },
        )
        .expect("the steer reply carries an error");
    assert_eq!(error.code, "no_turn");
    assert_eq!(
        error.message,
        "Claude is not working on a turn that can take a message."
    );
}

#[test]
fn helper_frames_carry_the_expected_values() {
    let decoded: Vec<Incoming> = frames("from_helper")
        .iter()
        .map(|frame| protocol::decode(&serde_json::to_vec(frame).unwrap()).unwrap())
        .collect();
    let Incoming::Reply {
        id: 2,
        ok: true,
        data,
        ..
    } = &decoded[1]
    else {
        panic!("second frame is the open_session reply");
    };
    let session: protocol::SessionData = serde_json::from_value(data.clone()).unwrap();
    assert!(session.auth.ok);
    assert_eq!(session.account.provider.as_deref(), Some("firstParty"));
    assert_eq!(session.models[1].name, "Haiku");
    assert!(session.models[1].efforts.is_empty());
    assert_eq!(session.commands[0].name, "compact");
    assert_eq!(
        session.commands[0].argument_hint,
        "<optional custom summarization instructions>"
    );
    assert_eq!(session.commands[1].aliases, ["pr-review"]);
    let name = decoded
        .iter()
        .find_map(|frame| match frame {
            Incoming::Reply {
                id: 12,
                ok: true,
                data,
                ..
            } => Some(data),
            _ => None,
        })
        .expect("the name_task reply");
    let name: protocol::NameData = serde_json::from_value(name.clone()).unwrap();
    assert_eq!(name.title, "Add a JSON output flag");
    assert!(decoded.iter().any(|frame| matches!(
        frame,
        Incoming::Request { id, request: protocol::HostRequest::Permission { command: Some(command), path: None, .. } }
            if id == "r2" && command == "npm install left-pad"
    )));
    assert!(decoded.iter().any(|frame| matches!(
        frame,
        Incoming::Event(Event::TurnFinished {
            turn: 5,
            status: protocol::TurnStatus::Interrupted,
            error: None
        })
    )));
}

#[test]
fn tool_calls_progress_and_usage_carry_the_expected_values() {
    let events: Vec<Event> = frames("from_helper")
        .iter()
        .filter_map(
            |frame| match protocol::decode(&serde_json::to_vec(frame).unwrap()).unwrap() {
                Incoming::Event(event) => Some(event),
                _ => None,
            },
        )
        .collect();
    assert!(events.contains(&Event::Activity {
        kind: "read".into(),
        label: "src/cli.rs".into(),
        id: Some("toolu_r".into()),
        tool: Some("Read".into()),
        parent: Some("toolu_a".into()),
        detail: Some(ToolDetail::Read {
            path: "src/cli.rs".into(),
            offset: Some(1),
            limit: Some(20),
            truncated: false,
        }),
    }));
    assert!(events.contains(&Event::ToolResult {
        id: "toolu_b".into(),
        output: "test result: FAILED".into(),
        is_error: true,
        truncated: false,
    }));
    assert!(events.contains(&Event::Progress {
        state: ProgressState::Tool,
        tool: Some("Bash".into()),
    }));
    assert!(events.contains(&Event::Progress {
        state: ProgressState::Compacting,
        tool: None,
    }));
    assert!(events.contains(&Event::Cache {
        at_ms: Some(TIME),
        ttl: Some("1h".into()),
    }));
    assert!(events.contains(&Event::Limits {
        five_hour: Some(WireLimit {
            pct: 42.0,
            resets_at: Some(1_763_480_000),
        }),
        seven_day: None,
        scoped: Vec::new(),
        source: Some("rate_limit_event".into()),
    }));
    assert!(events.contains(&Event::UsageContext {
        used: Some(5345),
        max: Some(200_000),
        percent: Some(2.7),
        model: Some("claude-opus-5-5".into()),
        categories: None,
        auto_compact_at: None,
    }));
    assert!(events.contains(&Event::SessionInfo {
        model: Some("claude-opus-5-5".into()),
    }));
}

/// Every event the helper sends in the fixture, in order.
fn helper_events() -> Vec<Event> {
    frames("from_helper")
        .iter()
        .filter_map(
            |frame| match protocol::decode(&serde_json::to_vec(frame).unwrap()).unwrap() {
                Incoming::Event(event) => Some(event),
                _ => None,
            },
        )
        .collect()
}

#[test]
fn jobs_carry_the_expected_values() {
    let lists: Vec<Vec<Job>> = helper_events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Jobs { jobs } => Some(jobs),
            _ => None,
        })
        .collect();
    let first = lists.first().expect("the fixture sends jobs");
    assert_eq!(first[0].id, "task_agent");
    assert_eq!(first[0].kind, JobKind::Agent);
    assert_eq!(first[0].agent_type.as_deref(), Some("explorer"));
    assert!(!first[0].background);

    let ids = |jobs: &[Job]| -> Vec<String> { jobs.iter().map(|job| job.id.clone()).collect() };
    let (stopped, earlier) = lists.split_last().unwrap();
    assert_eq!(
        ids(stopped),
        ["task_wf", "task_bg"],
        "the shell leaves the list when it was stopped"
    );
    // The list as the `jobs` turn left it, before Tandem stopped the shell.
    let last = earlier.last().unwrap();
    assert_eq!(ids(last), ["task_wf", "task_shell", "task_bg"]);
    let (workflow, shell, agent) = (&last[0], &last[1], &last[2]);
    assert_eq!(workflow.kind, JobKind::Workflow);
    assert!(workflow.background);
    assert_eq!(
        workflow.workflow,
        Some(WorkflowProgress {
            name: Some("build-execute".into()),
            done: 1,
            failed: 1,
            queued: 1,
            total: 4,
            phases: vec![WorkflowPhase {
                title: "plan".into(),
                done: 1,
                failed: 1,
                total: 4,
            }],
            agents: vec![WorkflowAgent {
                label: "plan #2 implement".into(),
                agent_type: Some("implementer".into()),
                started_ms: Some(TIME),
                last_tool: Some("Edit".into()),
            }],
        })
    );
    assert_eq!(shell.kind, JobKind::Shell);
    assert_eq!(shell.tool_use_id.as_deref(), Some("toolu_s"));
    assert_eq!(shell.description, "Start the dev server");
    assert_eq!(agent.kind, JobKind::Agent);
    assert_eq!(agent.agent_type.as_deref(), Some("general"));
    assert_eq!(agent.tool_use_id.as_deref(), Some("toolu_k"));
    assert!(last.iter().all(|job| job.started_ms == Some(TIME)));
}

#[test]
fn subagent_text_carries_the_expected_values() {
    let events = helper_events();
    let started = events
        .iter()
        .position(|event| *event == Event::TurnStarted { turn: 13 })
        .expect("the jobs turn starts");
    let finished = events
        .iter()
        .position(|event| matches!(event, Event::TurnFinished { turn: 13, .. }))
        .expect("the jobs turn finishes");
    let texts: Vec<(&str, SubagentKind, &str)> = events[started..finished]
        .iter()
        .filter_map(|event| match event {
            Event::SubagentText { parent, kind, text } => {
                Some((parent.as_str(), *kind, text.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        texts,
        [
            (
                "toolu_j",
                SubagentKind::Prompt,
                "Find the callers of parse."
            ),
            ("toolu_j", SubagentKind::Thinking, "Search src for parse(."),
            ("toolu_j", SubagentKind::Text, "Searching src."),
            (
                "toolu_j",
                SubagentKind::Text,
                "parse is called once, in src/main.rs."
            ),
            ("toolu_j", SubagentKind::Ended, "completed"),
            ("toolu_k", SubagentKind::Prompt, "Watch the logs."),
            ("toolu_m", SubagentKind::Prompt, "Summarize the diff."),
            ("toolu_m", SubagentKind::Ended, "completed"),
            (
                "toolu_m",
                SubagentKind::Report,
                "The diff renames parse to parse_args."
            ),
        ]
    );
}

#[test]
fn a_turn_claude_code_starts_on_its_own_has_a_start_and_an_end() {
    let events = helper_events();
    let position = |wanted: &Event| {
        events
            .iter()
            .position(|event| event == wanted)
            .unwrap_or_else(|| panic!("the fixture has {wanted:?}"))
    };
    let started = position(&Event::UnpromptedTurnStarted);
    let text = position(&Event::AssistantText {
        text: "The background agent finished.".into(),
    });
    let finished = position(&Event::UnpromptedTurnFinished);
    assert!(
        started < text && text < finished,
        "{started} {text} {finished}"
    );
    assert!(
        !events[started..finished].iter().any(|event| matches!(
            event,
            Event::TurnStarted { .. } | Event::TurnFinished { .. }
        )),
        "Tandem sent no turn"
    );
}

#[test]
fn the_question_frames_decode() {
    let questions = frames("from_helper")
        .iter()
        .find_map(
            |frame| match protocol::decode(&serde_json::to_vec(frame).unwrap()).unwrap() {
                Incoming::Request {
                    id,
                    request: protocol::HostRequest::Question { questions },
                } if id == "r3" => Some(questions),
                _ => None,
            },
        )
        .expect("the fixture asks question r3");
    assert_eq!(questions.len(), 2);
    assert_eq!(questions[0].header, "Layout");
    assert!(!questions[0].multi_select);
    assert_eq!(
        questions[0].options[0].preview.as_deref(),
        Some("<p><b>Sidebar</b> layout</p><script>document.body.textContent=1</script>")
    );
    assert!(questions[1].multi_select);
    assert_eq!(questions[1].options[0].preview, None);
    assert!(
        helper_events().contains(&Event::QuestionCancelled { id: "r4".into() }),
        "the fixture cancels question r4"
    );
}

#[test]
fn encode_adds_the_version_and_a_newline() {
    let bytes = protocol::encode(&Outgoing::Hello { id: 1 }).unwrap();
    assert_eq!(bytes.last(), Some(&b'\n'));
    assert_eq!(bytes.iter().filter(|byte| **byte == b'\n').count(), 1);
    let value: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(value, json!({"v": 1, "type": "hello", "id": 1}));
}

#[test]
fn decode_rejects_another_protocol_version() {
    let line = br#"{"v":2,"type":"reply","id":1,"ok":true,"data":{}}"#;
    assert!(protocol::decode(line).is_err());
}
