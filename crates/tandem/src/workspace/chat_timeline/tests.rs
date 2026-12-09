use super::*;
use tandem_claude::view::{SubagentRow, SubagentStatus, SubagentView};
use tandem_core::chat::{CheckResult, EditChange};

fn item(id: i64, kind: ItemKind) -> ChatItem {
    ChatItem {
        id,
        created_at_ms: id * 1000,
        kind,
    }
}

fn user(text: &str) -> ItemKind {
    ItemKind::user(text)
}

fn reply(text: &str) -> ItemKind {
    ItemKind::Assistant { text: text.into() }
}

fn notice(text: &str) -> ItemKind {
    ItemKind::Notice { text: text.into() }
}

/// A tool call with `id`, made by the subagent call `parent` when given.
fn call(
    id: &str,
    parent: Option<&str>,
    detail: Option<ToolDetail>,
    result: Option<ToolResult>,
) -> ItemKind {
    ItemKind::Activity {
        kind: ActivityKind::Tool,
        label: "x".into(),
        id: Some(id.into()),
        tool: Some("Bash".into()),
        parent: parent.map(str::to_owned),
        detail,
        result,
    }
}

fn ok(output: &str) -> Option<ToolResult> {
    Some(ToolResult {
        output: output.into(),
        is_error: false,
        truncated: false,
    })
}

fn failed(output: &str) -> Option<ToolResult> {
    Some(ToolResult {
        output: output.into(),
        is_error: true,
        truncated: false,
    })
}

fn agent(description: &str) -> Option<ToolDetail> {
    Some(ToolDetail::Agent {
        description: description.into(),
        subagent_type: Some("explorer".into()),
        truncated: false,
    })
}

fn bash(command: &str) -> Option<ToolDetail> {
    Some(ToolDetail::Bash {
        command: command.into(),
        description: None,
        truncated: false,
    })
}

#[test]
fn an_item_is_in_the_running_turn_when_made_after_it_started() {
    let made = item(5, reply("hi"));
    assert!(in_running_turn(&made, Some(5000)));
    assert!(in_running_turn(&made, Some(4000)));
    assert!(!in_running_turn(&made, Some(6000)));
    assert!(!in_running_turn(&made, None));
}

#[test]
fn tool_dots_follow_the_result_and_the_turn() {
    let running = call("t1", None, None, None);
    assert_eq!(dot_state(&running, true), DotState::Working);
    assert_eq!(dot_state(&running, false), DotState::Stopped);
    let done = call("t1", None, None, ok("fine"));
    assert_eq!(dot_state(&done, true), DotState::Done);
    assert_eq!(dot_state(&done, false), DotState::Done);
    let error = call("t1", None, None, failed("no such file"));
    assert_eq!(dot_state(&error, true), DotState::Failed);
    assert_eq!(dot_state(&error, false), DotState::Failed);
}

#[test]
fn dot_marks_differ_by_shape() {
    assert_eq!(dot_mark(DotState::Plain), (DotMark::Filled, None));
    assert_eq!(
        dot_mark(DotState::Working),
        (DotMark::Ring, Some("Running"))
    );
    assert_eq!(dot_mark(DotState::Done), (DotMark::Check, Some("Done")));
    assert_eq!(dot_mark(DotState::Failed), (DotMark::Cross, Some("Failed")));
    assert_eq!(
        dot_mark(DotState::Stopped),
        (DotMark::Square, Some("Stopped"))
    );
    assert_eq!(dot_mark(DotState::Notice), (DotMark::Square, None));
    // A notice shares the stopped square: its own text names it.
    let states = [
        DotState::Plain,
        DotState::Working,
        DotState::Done,
        DotState::Failed,
        DotState::Stopped,
    ];
    let marks: Vec<DotMark> = states.into_iter().map(|state| dot_mark(state).0).collect();
    for (index, mark) in marks.iter().enumerate() {
        assert!(
            !marks[index + 1..].contains(mark),
            "{mark:?} marks two states"
        );
    }
}

#[test]
fn old_history_tool_calls_get_a_plain_dot() {
    let old = ItemKind::activity(ActivityKind::Read, "src/cli.rs");
    assert_eq!(dot_state(&old, false), DotState::Plain);
    assert_eq!(dot_state(&old, true), DotState::Plain);
}

#[test]
fn text_cards_and_notices_have_fixed_dots() {
    assert_eq!(dot_state(&reply("hi"), true), DotState::Plain);
    assert_eq!(dot_state(&notice("Stopped."), false), DotState::Notice);
    assert_eq!(
        dot_state(&notice("Step 2 done: add the flag."), true),
        DotState::Notice
    );
    let check = |passed| ItemKind::Check {
        result: CheckResult {
            step: Some(0),
            passed,
            explanation: String::new(),
            findings: Vec::new(),
        },
    };
    assert_eq!(dot_state(&check(true), false), DotState::Done);
    assert_eq!(dot_state(&check(false), false), DotState::Plain);
    let changes = ItemKind::Changes {
        change_set: "c".into(),
    };
    assert_eq!(dot_state(&changes, true), DotState::Plain);
}

#[test]
fn a_permission_dot_waits_then_shows_the_answer() {
    let permission = |allowed| ItemKind::Permission {
        title: "Run a command?".into(),
        detail: String::new(),
        command: None,
        allowed,
    };
    assert_eq!(dot_state(&permission(None), true), DotState::Working);
    assert_eq!(dot_state(&permission(None), false), DotState::Stopped);
    assert_eq!(dot_state(&permission(Some(true)), false), DotState::Done);
    assert_eq!(
        dot_state(&permission(Some(false)), false),
        DotState::Stopped
    );
}

fn gutter(header: bool, line_above: bool, line_below: bool) -> Gutter {
    Gutter {
        header,
        line_above,
        line_below,
    }
}

fn claude(item: usize, gutter: Gutter) -> Row {
    Row::Claude {
        item,
        count: 1,
        nested: Vec::new(),
        gutter,
    }
}

/// A call alone, merged with no other.
fn once(item: usize) -> Merged {
    Merged { item, count: 1 }
}

#[test]
fn the_timeline_puts_the_user_apart_and_heads_each_run_of_claude() {
    let items = [
        item(1, user("Add a flag")),
        item(2, reply("Looking.")),
        item(3, call("t1", None, None, ok(""))),
        item(4, reply("Done.")),
        item(5, user("Thanks")),
        item(6, notice("Stopped.")),
    ];
    assert_eq!(
        timeline(&items, false, false),
        [
            Row::You(0),
            claude(1, gutter(true, false, true)),
            claude(2, gutter(false, true, true)),
            claude(3, gutter(false, true, false)),
            Row::You(4),
            claude(5, gutter(true, false, false)),
        ]
    );
}

#[test]
fn the_timeline_starts_with_claude_when_claude_speaks_first() {
    let items = [item(1, reply("Hello.")), item(2, reply("More."))];
    assert_eq!(
        timeline(&items, false, false),
        [
            claude(0, gutter(true, false, true)),
            claude(1, gutter(false, true, false)),
        ]
    );
    assert!(timeline(&[], false, false).is_empty());
}

#[test]
fn streaming_text_and_the_working_row_close_the_last_run() {
    let items = [item(1, user("Go")), item(2, call("t1", None, None, None))];
    assert_eq!(
        timeline(&items, true, true),
        [
            Row::You(0),
            claude(1, gutter(true, false, true)),
            Row::Streaming(gutter(false, true, true)),
            Row::Working(gutter(false, true, false)),
        ]
    );
    // Right after the user's message, the working row starts Claude's run.
    assert_eq!(
        timeline(&items[..1], false, true),
        [Row::You(0), Row::Working(gutter(true, false, false))]
    );
    assert_eq!(
        timeline(&[], true, false),
        [Row::Streaming(gutter(true, false, false))]
    );
}

#[test]
fn subagent_calls_nest_under_their_agent_call() {
    let items = [
        item(1, user("Explore")),
        item(2, call("a1", None, agent("Find the loader"), None)),
        item(3, call("t1", Some("a1"), None, ok(""))),
        item(4, reply("Still here.")),
        item(5, call("t2", Some("a1"), None, ok(""))),
        // A call of a subagent the chat never showed stays on its own row.
        item(6, call("t3", Some("gone"), None, ok(""))),
    ];
    assert_eq!(
        timeline(&items, false, false),
        [
            Row::You(0),
            Row::Claude {
                item: 1,
                count: 1,
                nested: vec![once(2), once(4)],
                gutter: gutter(true, false, true),
            },
            claude(3, gutter(false, true, true)),
            claude(5, gutter(false, true, false)),
        ]
    );
}

#[test]
fn calls_of_a_nested_agent_nest_under_the_outer_agent() {
    let items = [
        item(1, call("a1", None, agent("Outer"), None)),
        item(2, call("a2", Some("a1"), agent("Inner"), None)),
        item(3, call("t1", Some("a2"), None, None)),
    ];
    assert_eq!(
        timeline(&items, false, false),
        [Row::Claude {
            item: 0,
            count: 1,
            nested: vec![once(1), once(2)],
            gutter: gutter(true, false, false),
        }]
    );
}

#[test]
fn the_same_call_in_a_row_is_one_row_with_its_count() {
    let mut items = vec![item(1, user("Wait"))];
    for n in 1..=3 {
        items.push(item(
            n + 1,
            call(&format!("t{n}"), None, bash("sleep 55"), failed("Blocked")),
        ));
    }
    items.push(item(5, call("t4", None, bash("echo hi"), ok("hi"))));
    items.push(item(
        6,
        call("t5", None, bash("sleep 55"), failed("Blocked")),
    ));
    assert_eq!(
        timeline(&items, false, false),
        [
            Row::You(0),
            Row::Claude {
                item: 1,
                count: 3,
                nested: vec![],
                gutter: gutter(true, false, true),
            },
            claude(4, gutter(false, true, true)),
            claude(5, gutter(false, true, false)),
        ]
    );
}

#[test]
fn calls_that_differ_or_have_not_returned_keep_their_rows() {
    let sleep = |id: &str| call(id, None, bash("sleep 55"), failed("Blocked"));
    // The same tool, input and result, with other ids.
    assert!(same_call(&sleep("t1"), &sleep("t2")));
    // Another command.
    assert!(!same_call(
        &sleep("t1"),
        &call("t2", None, bash("sleep 56"), failed("Blocked"))
    ));
    // Another output.
    assert!(!same_call(
        &sleep("t1"),
        &call("t2", None, bash("sleep 55"), failed("Blocked again"))
    ));
    // The same output, but one is an error.
    assert!(!same_call(
        &sleep("t1"),
        &call("t2", None, bash("sleep 55"), ok("Blocked"))
    ));
    // Made by another caller.
    assert!(!same_call(
        &sleep("t1"),
        &call("t2", Some("a1"), bash("sleep 55"), failed("Blocked"))
    ));
    // Neither has returned.
    assert!(!same_call(
        &call("t1", None, bash("sleep 55"), None),
        &call("t2", None, bash("sleep 55"), None)
    ));
    // Saved before calls had details.
    assert!(!same_call(
        &call("t1", None, None, failed("Blocked")),
        &call("t2", None, None, failed("Blocked"))
    ));
    // Subagent calls.
    assert!(!same_call(
        &call("a1", None, agent("Look"), ok("done")),
        &call("a2", None, agent("Look"), ok("done"))
    ));
    // Text between two same calls keeps them apart.
    let items = [
        item(1, sleep("t1")),
        item(2, reply("Again.")),
        item(3, sleep("t2")),
    ];
    assert_eq!(
        timeline(&items, false, false),
        [
            claude(0, gutter(true, false, true)),
            claude(1, gutter(false, true, true)),
            claude(2, gutter(false, true, false)),
        ]
    );
}

/// A subagent call, then three same calls under it and one other.
fn subagent_with_same_calls() -> Vec<ChatItem> {
    let mut items = vec![item(1, call("a1", None, agent("Look"), None))];
    for n in 1..=3 {
        items.push(item(
            n + 1,
            call(&format!("g{n}"), Some("a1"), bash("grep x"), ok("")),
        ));
    }
    items.push(item(5, call("r1", Some("a1"), bash("cat y"), ok("y"))));
    items
}

#[test]
fn same_calls_under_a_subagent_merge_under_its_line() {
    let items = subagent_with_same_calls();
    assert_eq!(
        timeline(&items, false, false),
        [Row::Claude {
            item: 0,
            count: 1,
            nested: vec![Merged { item: 1, count: 3 }, once(4)],
            gutter: gutter(true, false, false),
        }]
    );
}

#[test]
fn merge_calls_counts_each_run() {
    let items = subagent_with_same_calls();
    assert_eq!(
        merge_calls(&items, &[1, 2, 3, 4]),
        [Merged { item: 1, count: 3 }, once(4)]
    );
    // Runs follow the order given.
    assert_eq!(merge_calls(&items, &[2, 4, 3]), [once(2), once(4), once(3)]);
    assert!(merge_calls(&items, &[]).is_empty());
    // An index past the items never merges.
    assert_eq!(merge_calls(&items, &[0, 99]), [once(0), once(99)]);
}

#[test]
fn repeat_labels_group_digits_by_thousands() {
    assert_eq!(repeat_label(2), "× 2");
    assert_eq!(repeat_label(999), "× 999");
    assert_eq!(repeat_label(1000), "× 1,000");
    assert_eq!(repeat_label(50_000), "× 50,000");
    assert_eq!(repeat_label(1_234_567), "× 1,234,567");
}

/// A user's message, then the same blocked call 50,000 times in a row, then 5,000
/// different calls: a runaway loop of Claude's.
fn runaway_items() -> Vec<ChatItem> {
    let mut items = vec![item(0, user("Wait for the build"))];
    for n in 1..=50_000 {
        items.push(item(
            n,
            call(
                &format!("w{n}"),
                None,
                bash("sleep 55; test -s out"),
                failed("Blocked: sleep 55 followed by test -s"),
            ),
        ));
    }
    for n in 50_001..=55_000 {
        items.push(item(
            n,
            call(
                &format!("e{n}"),
                None,
                bash(&format!("echo step {n}")),
                ok(&format!("step {n}")),
            ),
        ));
    }
    items
}

#[test]
fn a_runaway_loop_of_fifty_thousand_calls_builds_into_a_few_rows() {
    let items = runaway_items();
    let started = std::time::Instant::now();
    let rows = timeline(&items, false, true);
    let took = started.elapsed();
    assert!(
        took < Duration::from_secs(5),
        "55,000 items took {took:?} to build"
    );
    assert_eq!(rows.len(), 1 + 1 + 5_000 + 1);
    assert!(matches!(
        rows[1],
        Row::Claude {
            item: 1,
            count: 50_000,
            ..
        }
    ));
}

#[test]
fn changed_rows_keeps_what_the_two_share() {
    assert_eq!(changed_rows(&[1, 2, 3], &[1, 2, 3]), None);
    assert_eq!(changed_rows::<u8>(&[], &[]), None);
    // Appended.
    assert_eq!(changed_rows(&[1, 2, 3], &[1, 2, 3, 4]), Some((3..3, 1)));
    // Before an unchanged end.
    assert_eq!(changed_rows(&[1, 2, 9], &[1, 2, 5, 9]), Some((2..2, 1)));
    // Replaced.
    assert_eq!(changed_rows(&[1, 2, 3], &[1, 7, 3]), Some((1..2, 1)));
    // From nothing, and to nothing.
    assert_eq!(changed_rows(&[], &[1, 2]), Some((0..0, 2)));
    assert_eq!(changed_rows(&[1, 2], &[]), Some((0..2, 0)));
    // A run that grew.
    assert_eq!(changed_rows(&[1, 2, 2], &[1, 2, 2, 2]), Some((3..3, 1)));
}

#[test]
fn one_more_call_after_fifty_thousand_changes_only_the_end() {
    let mut items = runaway_items();
    let rows = timeline(&items, false, true);
    items.push(item(
        55_001,
        call("e55001", None, bash("echo step 55001"), ok("step 55001")),
    ));
    let next = timeline(&items, false, true);
    // One new row before the unchanged Working row.
    assert_eq!(changed_rows(&rows, &next), Some((5_002..5_002, 1)));
    // Not next to the merged run, so it gets a row of its own.
    items.push(item(
        55_002,
        call(
            "w55002",
            None,
            bash("sleep 55; test -s out"),
            failed("Blocked: sleep 55 followed by test -s"),
        ),
    ));
    assert_eq!(
        changed_rows(&next, &timeline(&items, false, true)),
        Some((5_003..5_003, 1))
    );
}

/// The read-only view of a subagent titled "Look" with `prompt`, `rows` and `status`.
fn subagent(prompt: Option<&str>, rows: Vec<SubagentRow>, status: SubagentStatus) -> SubagentView {
    SubagentView {
        title: "Look".into(),
        agent_type: None,
        prompt: prompt.map(str::to_owned),
        rows,
        status,
    }
}

#[test]
fn a_running_subagent_has_its_prompt_its_merged_rows_and_a_working_line() {
    let items = [
        item(1, call("g1", Some("a1"), bash("grep x"), ok(""))),
        item(2, call("g2", Some("a1"), bash("grep x"), ok(""))),
        item(3, call("r1", Some("a1"), bash("cat y"), ok("y"))),
    ];
    let view = subagent(
        Some("Find x"),
        vec![
            SubagentRow::Text("Looking.".into()),
            SubagentRow::Tool {
                item: 0,
                nested: vec![],
            },
            SubagentRow::Tool {
                item: 1,
                nested: vec![],
            },
            SubagentRow::Tool {
                item: 2,
                nested: vec![],
            },
            SubagentRow::Result("Found it.".into()),
        ],
        SubagentStatus::Running {
            doing: "Running Grep…".into(),
            elapsed: Some("3s".into()),
        },
    );
    assert_eq!(
        subagent_lines(&view, &items),
        [
            SubagentLine::Prompt("Find x".into()),
            SubagentLine::Text {
                text: "Looking.".into(),
                gutter: nested_gutter(0, 5),
            },
            SubagentLine::Tool {
                item: 0,
                count: 2,
                nested: vec![],
                gutter: nested_gutter(1, 5),
            },
            SubagentLine::Tool {
                item: 2,
                count: 1,
                nested: vec![],
                gutter: nested_gutter(2, 5),
            },
            SubagentLine::Result {
                text: "Found it.".into(),
                gutter: nested_gutter(3, 5),
            },
            SubagentLine::Working {
                doing: "Running Grep…".into(),
                elapsed: Some("3s".into()),
                gutter: nested_gutter(4, 5),
            },
        ]
    );
}

#[test]
fn a_finished_subagent_has_no_prompt_line_or_working_line() {
    let view = subagent(
        None,
        vec![
            SubagentRow::Text("a".into()),
            SubagentRow::Result("b".into()),
        ],
        SubagentStatus::Finished,
    );
    assert_eq!(
        subagent_lines(&view, &[]),
        [
            SubagentLine::Text {
                text: "a".into(),
                gutter: nested_gutter(0, 2),
            },
            // The last line has no line below.
            SubagentLine::Result {
                text: "b".into(),
                gutter: nested_gutter(1, 2),
            },
        ]
    );
}

#[test]
fn a_tool_row_with_nested_calls_keeps_its_row_and_merges_its_calls() {
    let items = [
        item(1, call("a2", Some("a1"), agent("Inner"), ok("done"))),
        item(2, call("l1", Some("a2"), bash("ls"), ok("x"))),
        item(3, call("l2", Some("a2"), bash("ls"), ok("x"))),
        item(4, call("a3", Some("a1"), agent("Inner"), ok("done"))),
    ];
    let view = subagent(
        None,
        vec![
            SubagentRow::Tool {
                item: 0,
                nested: vec![1, 2],
            },
            SubagentRow::Tool {
                item: 3,
                nested: vec![],
            },
        ],
        SubagentStatus::Finished,
    );
    // Agent calls never merge, and a row with nested calls never merges.
    assert_eq!(
        subagent_lines(&view, &items),
        [
            SubagentLine::Tool {
                item: 0,
                count: 1,
                nested: vec![Merged { item: 1, count: 2 }],
                gutter: nested_gutter(0, 2),
            },
            SubagentLine::Tool {
                item: 3,
                count: 1,
                nested: vec![],
                gutter: nested_gutter(1, 2),
            },
        ]
    );
}

#[test]
fn nested_rows_are_joined_by_lines_without_a_header() {
    assert_eq!(nested_gutter(0, 1), gutter(false, false, false));
    assert_eq!(nested_gutter(0, 3), gutter(false, false, true));
    assert_eq!(nested_gutter(1, 3), gutter(false, true, true));
    assert_eq!(nested_gutter(2, 3), gutter(false, true, false));
}

#[test]
fn a_block_is_as_tall_as_its_most_lines_with_its_padding_and_border() {
    // 16 lines of 18 px, 4 px of padding above and below and a 1 px border.
    assert_eq!(BLOCK_LINES, 16);
    assert_eq!(block_max_height(18.), 16. * 18. + 8. + 2.);
    assert_eq!(block_max_height(21.), 16. * 21. + 8. + 2.);
}

#[test]
fn a_copy_is_confirmed_on_the_button_that_copied_only() {
    let mut confirmation = CopyConfirmation::default();
    assert!(!confirmation.shows(&CopyKey::Tool(7)));
    confirmation.copied(CopyKey::Tool(7));
    assert!(confirmation.shows(&CopyKey::Tool(7)));
    assert!(!confirmation.shows(&CopyKey::Tool(8)));
    assert!(!confirmation.shows(&CopyKey::SignIn));
    assert_eq!(confirmation.shown(), Some(&CopyKey::Tool(7)));
}

#[test]
fn a_confirmation_ends_when_its_time_runs_out() {
    let mut confirmation = CopyConfirmation::default();
    let ticket = confirmation.copied(CopyKey::SignIn);
    assert!(confirmation.expire(ticket));
    assert!(!confirmation.shows(&CopyKey::SignIn));
    // Nothing left to end: the chat need not redraw.
    assert!(!confirmation.expire(ticket));
}

#[test]
fn a_later_copy_takes_over_and_outlasts_the_earlier_timer() {
    let mut confirmation = CopyConfirmation::default();
    let first = confirmation.copied(CopyKey::Step(0));
    let second = confirmation.copied(CopyKey::Tool(3));
    assert!(!confirmation.shows(&CopyKey::Step(0)));
    // The first click's timer ends nothing.
    assert!(!confirmation.expire(first));
    assert!(confirmation.shows(&CopyKey::Tool(3)));
    assert!(confirmation.expire(second));
    assert_eq!(confirmation.shown(), None);
}

#[test]
fn copying_again_with_the_same_button_starts_its_time_again() {
    let mut confirmation = CopyConfirmation::default();
    let block = || CopyKey::Block {
        view: "chat-text-4".into(),
        offset: 12,
    };
    let first = confirmation.copied(block());
    let again = confirmation.copied(block());
    assert!(!confirmation.expire(first));
    assert!(confirmation.shows(&block()));
    assert!(confirmation.expire(again));
}

#[test]
fn code_blocks_of_different_replies_are_told_apart() {
    let mut confirmation = CopyConfirmation::default();
    confirmation.copied(CopyKey::Block {
        view: "chat-text-4".into(),
        offset: 12,
    });
    assert!(!confirmation.shows(&CopyKey::Block {
        view: "chat-text-5".into(),
        offset: 12,
    }));
    assert!(!confirmation.shows(&CopyKey::Block {
        view: "chat-text-4".into(),
        offset: 80,
    }));
}

#[test]
fn clearing_ends_any_confirmation() {
    let mut confirmation = CopyConfirmation::default();
    let ticket = confirmation.copied(CopyKey::Tool(1));
    confirmation.clear();
    assert_eq!(confirmation.shown(), None);
    assert!(!confirmation.expire(ticket));
}

#[test]
fn a_confirmation_shows_for_about_a_second() {
    assert!(COPY_CONFIRMATION >= Duration::from_secs(1));
    assert!(COPY_CONFIRMATION <= Duration::from_millis(1500));
}

#[test]
fn a_fence_label_is_its_language_when_it_names_one() {
    assert_eq!(fence_label(Some("sh")).as_deref(), Some("sh"));
    assert_eq!(fence_label(Some(" rust ")).as_deref(), Some("rust"));
    assert_eq!(fence_label(Some("")), None);
    assert_eq!(fence_label(Some("   ")), None);
    assert_eq!(fence_label(None), None);
}

fn lines(diff: &[DiffLine]) -> Vec<String> {
    diff.iter()
        .map(|line| {
            let sign = match line.sign {
                DiffSign::Same => ' ',
                DiffSign::Removed => '-',
                DiffSign::Added => '+',
                DiffSign::Gap => '~',
            };
            format!("{sign}{}", line.text)
        })
        .collect()
}

#[test]
fn line_diff_keeps_shared_lines_and_shows_removals_before_additions() {
    let old = "fn main() {\n    let x = 1;\n    run(x);\n}";
    let new = "fn main() {\n    let x = 2;\n    let y = 3;\n    run(x);\n}";
    let diff = line_diff(old, new);
    assert_eq!(
        lines(&diff),
        [
            " fn main() {",
            "-    let x = 1;",
            "+    let x = 2;",
            "+    let y = 3;",
            "     run(x);",
            " }",
        ]
    );
    assert_eq!(diff_counts(&diff), (2, 1));
}

#[test]
fn line_diff_handles_empty_sides_and_equal_texts() {
    assert_eq!(lines(&line_diff("", "a\nb")), ["+a", "+b"]);
    assert_eq!(lines(&line_diff("a\nb\n", "")), ["-a", "-b"]);
    assert_eq!(lines(&line_diff("a\nb", "a\nb")), [" a", " b"]);
    assert!(line_diff("", "").is_empty());
    assert_eq!(diff_counts(&line_diff("a\nb", "a\nb")), (0, 0));
}

#[test]
fn line_diff_finds_the_longest_shared_lines_in_the_middle() {
    let old = "a\nb\nc\nd\ne";
    let new = "a\nc\nx\ne";
    assert_eq!(
        lines(&line_diff(old, new)),
        [" a", "-b", " c", "-d", "+x", " e"]
    );
}

#[test]
fn line_diff_of_huge_texts_replaces_the_changed_middle_whole() {
    let old: String = (0..1200).map(|n| format!("old {n}\n")).collect();
    let new: String = (0..1200).map(|n| format!("new {n}\n")).collect();
    let diff = line_diff(&format!("top\n{old}end"), &format!("top\n{new}end"));
    assert_eq!(diff.len(), 2402);
    assert_eq!(diff[0].sign, DiffSign::Same);
    assert!(
        diff[1..1201]
            .iter()
            .all(|line| line.sign == DiffSign::Removed)
    );
    assert!(
        diff[1201..2401]
            .iter()
            .all(|line| line.sign == DiffSign::Added)
    );
    assert_eq!(diff[2401].text, "end");
}

#[test]
fn plain_output_drops_terminal_codes_and_overwritten_text() {
    assert_eq!(plain_output("\u{1b}[1;32mok\u{1b}[0m test\n"), "ok test");
    assert_eq!(
        plain_output("\u{1b}]8;;https://x\u{7}link\u{1b}]8;;\u{7} done"),
        "link done"
    );
    assert_eq!(plain_output("10%\r50%\r100%\ndone\n\n"), "100%\ndone");
    assert_eq!(plain_output("a\r\nb"), "a\nb");
    assert_eq!(plain_output("\u{1b}(Bplain"), "plain");
    assert_eq!(plain_output(""), "");
}

#[test]
fn code_text_joins_lines_and_expands_tabs() {
    let code = code_text(["fn a() {", "\tb();", "}"]);
    assert_eq!(code.text, "fn a() {\n    b();\n}");
    assert_eq!(code.lines, [0..8, 9..17, 18..19]);
    assert_eq!(code_text([]), CodeText::default());
    let blank = code_text(["", "x"]);
    assert_eq!(blank.text, "\nx");
    assert_eq!(blank.lines, [0..0, 1..2]);
}

#[test]
fn split_runs_cuts_runs_at_line_ends() {
    // "ab\ncde\nf": lines 0..2, 3..6, 7..8.
    let line_ranges = [0..2, 3..6, 7..8];
    let runs = [(1..4, 'a'), (5..8, 'b')];
    assert_eq!(
        split_runs(&runs, &line_ranges),
        [
            vec![(1..2, 'a')],
            vec![(0..1, 'a'), (2..3, 'b')],
            vec![(0..1, 'b')]
        ]
    );
    assert_eq!(
        split_runs::<char>(&[], &line_ranges),
        [vec![], vec![], vec![]]
    );
}

#[test]
fn read_range_names_the_lines_read() {
    assert_eq!(read_range(None, None), None);
    assert_eq!(read_range(Some(10), Some(20)), Some("lines 10–29".into()));
    assert_eq!(read_range(Some(10), None), Some("from line 10".into()));
    assert_eq!(read_range(None, Some(50)), Some("lines 1–50".into()));
    assert_eq!(read_range(Some(0), Some(5)), Some("lines 1–5".into()));
    assert_eq!(read_range(Some(7), Some(1)), Some("line 7".into()));
}

#[test]
fn counted_says_one_or_many() {
    assert_eq!(counted(0, "tool call"), "0 tool calls");
    assert_eq!(counted(1, "tool call"), "1 tool call");
    assert_eq!(counted(3, "file"), "3 files");
}

#[test]
fn todo_marks_show_each_status() {
    assert_eq!(todo_mark("pending"), "☐");
    assert_eq!(todo_mark("in_progress"), "◐");
    assert_eq!(todo_mark("completed"), "☑");
    assert_eq!(todo_mark("something new"), "☐");
}

#[test]
fn search_results_are_the_hits_relative_to_the_project() {
    let output = "Found 2 files\n/work/app/src/a.rs\n/work/app/src/b.rs\n";
    assert_eq!(
        search_results(output, "/work/app"),
        ["src/a.rs", "src/b.rs"]
    );
    assert_eq!(
        search_count(SearchKind::Grep, output),
        Some("2 files".into())
    );

    let one = "Found 1 file\n/work/app/a.rs";
    assert_eq!(search_count(SearchKind::Grep, one), Some("1 file".into()));

    let content = "/work/app/src/a.rs:12:let x = 1;\n/work/app/src/b.rs:3:let y;\n";
    assert_eq!(
        search_results(content, "/work/app/"),
        ["src/a.rs:12:let x = 1;", "src/b.rs:3:let y;"]
    );
    assert_eq!(
        search_count(SearchKind::Grep, content),
        Some("2 lines".into())
    );

    let glob = "/work/app/a.rs\n/work/app/b.rs\n/work/app/c.rs\n(Results are truncated. Consider using a more specific path or pattern.)";
    assert_eq!(search_results(glob, "/work/app"), ["a.rs", "b.rs", "c.rs"]);
    assert_eq!(search_count(SearchKind::Glob, glob), Some("3 files".into()));

    assert!(search_results("No files found", "/work/app").is_empty());
    assert_eq!(
        search_count(SearchKind::Glob, "No files found"),
        Some("No matches".into())
    );
    assert_eq!(
        search_count(SearchKind::Grep, "No matches found"),
        Some("No matches".into())
    );
    assert_eq!(search_count(SearchKind::Glob, ""), None);
    // A path outside the project stays whole; a sibling folder is not cut.
    assert_eq!(
        search_results("/work/app2/x.rs\n/other/y.rs", "/work/app"),
        ["/work/app2/x.rs", "/other/y.rs"]
    );
}

fn view(detail: ToolDetail, result: Option<ToolResult>) -> ToolView {
    tool_view(
        ActivityKind::Tool,
        "label",
        Some("Tool"),
        Some(&detail),
        result.as_ref(),
        "/work/app",
    )
}

fn summary(title: &str, subject: Option<&str>, note: Option<&str>) -> ToolSummary {
    ToolSummary {
        title: title.into(),
        subject: subject.map(str::to_owned),
        note: note.map(str::to_owned),
        counts: None,
    }
}

#[test]
fn a_bash_call_shows_its_description_command_and_plain_output() {
    let bash = ToolDetail::Bash {
        command: "cargo test".into(),
        description: Some("Run the tests".into()),
        truncated: false,
    };
    assert_eq!(
        view(bash.clone(), None),
        ToolView {
            summary: summary("Bash", None, Some("Run the tests")),
            body: ToolBody::Command {
                command: "cargo test".into(),
                output: None,
                failed: false,
            },
            error: None,
        }
    );
    let ran = view(bash.clone(), failed("\u{1b}[31merror\u{1b}[0m: 2 failed\n"));
    assert_eq!(
        ran.body,
        ToolBody::Command {
            command: "cargo test".into(),
            output: Some("error: 2 failed".into()),
            failed: true,
        }
    );
    // Bash shows its own error in the output, not a second time.
    assert_eq!(ran.error, None);
    let quiet = view(bash, ok(""));
    assert_eq!(
        quiet.body,
        ToolBody::Command {
            command: "cargo test".into(),
            output: None,
            failed: false,
        }
    );
    let undescribed = view(
        ToolDetail::Bash {
            command: "ls".into(),
            description: Some("  ".into()),
            truncated: false,
        },
        None,
    );
    assert_eq!(undescribed.summary, summary("Bash", None, None));
}

#[test]
fn an_edit_shows_its_path_line_counts_and_diff() {
    let edit = ToolDetail::Edit {
        path: "src/cli.rs".into(),
        old: "let x = 1;".into(),
        new: "let x = 2;\nlet y = 3;".into(),
        replace_all: false,
        truncated: false,
    };
    let shown = view(edit, ok("The file was updated."));
    assert_eq!(
        shown.summary,
        ToolSummary {
            title: "Edit".into(),
            subject: Some("src/cli.rs".into()),
            note: None,
            counts: Some((2, 1)),
        }
    );
    assert_eq!(
        shown.body,
        ToolBody::Diff {
            lines: line_diff("let x = 1;", "let x = 2;\nlet y = 3;"),
            grammar: Some("rust"),
        }
    );
    assert_eq!(shown.error, None);

    let everywhere = view(
        ToolDetail::Edit {
            path: "notes.txt".into(),
            old: "a".into(),
            new: "b".into(),
            replace_all: true,
            truncated: false,
        },
        failed("String not found"),
    );
    assert_eq!(everywhere.summary.note.as_deref(), Some("every occurrence"));
    assert_eq!(
        everywhere.body,
        ToolBody::Diff {
            lines: line_diff("a", "b"),
            grammar: None,
        }
    );
    assert_eq!(everywhere.error.as_deref(), Some("String not found"));
}

#[test]
fn a_multi_edit_joins_its_edits_with_gaps() {
    let edits = ToolDetail::MultiEdit {
        path: "src/a.ts".into(),
        edits: vec![
            EditChange {
                old: "a".into(),
                new: "b".into(),
            },
            EditChange {
                old: "c\nd".into(),
                new: "c".into(),
            },
        ],
        truncated: false,
    };
    let shown = view(edits, None);
    assert_eq!(shown.summary.title, "Edit");
    assert_eq!(shown.summary.note.as_deref(), Some("2 edits"));
    assert_eq!(shown.summary.counts, Some((1, 2)));
    let ToolBody::Diff {
        lines: diff,
        grammar,
    } = shown.body
    else {
        panic!("not a diff");
    };
    assert_eq!(grammar, Some("typescript"));
    assert_eq!(lines(&diff), ["-a", "+b", "~", " c", "-d"]);
}

#[test]
fn a_write_shows_its_path_line_count_and_text() {
    let write = ToolDetail::Write {
        path: "src/main.py".into(),
        content: "def f():\n    return 1\n".into(),
        truncated: false,
    };
    assert_eq!(
        view(write, None),
        ToolView {
            summary: summary("Write", Some("src/main.py"), Some("2 lines")),
            body: ToolBody::File {
                text: "def f():\n    return 1\n".into(),
                grammar: Some("python"),
            },
            error: None,
        }
    );
    let one = view(
        ToolDetail::Write {
            path: "a".into(),
            content: "x".into(),
            truncated: false,
        },
        None,
    );
    assert_eq!(one.summary.note.as_deref(), Some("1 line"));
}

#[test]
fn a_read_is_one_line_with_its_range() {
    let read = |offset, limit| ToolDetail::Read {
        path: "src/lib.rs".into(),
        offset,
        limit,
        truncated: false,
    };
    assert_eq!(
        view(read(None, None), ok("1\tuse x;")),
        ToolView {
            summary: summary("Read", Some("src/lib.rs"), None),
            body: ToolBody::None,
            error: None,
        }
    );
    assert_eq!(
        view(read(Some(3), Some(4)), None).summary.note.as_deref(),
        Some("lines 3–6")
    );
    let missing = view(read(None, None), failed("File does not exist."));
    assert_eq!(missing.error.as_deref(), Some("File does not exist."));
}

#[test]
fn errors_lose_the_tags_claude_code_wraps_them_in() {
    let read = ToolDetail::Read {
        path: "src/lib.rs".into(),
        offset: None,
        limit: None,
        truncated: false,
    };
    let tagged = view(
        read,
        failed("<tool_use_error>String to replace not found in file.\nString: x</tool_use_error>"),
    );
    assert_eq!(
        tagged.error.as_deref(),
        Some("String to replace not found in file.\nString: x")
    );
    let bash = ToolDetail::Bash {
        command: "false".into(),
        description: None,
        truncated: false,
    };
    assert_eq!(
        view(bash, failed("<tool_use_error>Exit code 1</tool_use_error>")).body,
        ToolBody::Command {
            command: "false".into(),
            output: Some("Exit code 1".into()),
            failed: true,
        }
    );
}

#[test]
fn searches_show_the_pattern_where_and_what_they_found() {
    let grep = ToolDetail::Grep {
        pattern: "fn main".into(),
        path: Some("src".into()),
        glob: None,
        truncated: false,
    };
    assert_eq!(
        view(grep.clone(), ok("Found 1 file\n/work/app/src/main.rs")),
        ToolView {
            summary: summary("Search", Some("fn main"), Some("in src · 1 file")),
            body: ToolBody::Results(vec!["src/main.rs".into()]),
            error: None,
        }
    );
    assert_eq!(
        view(grep, None),
        ToolView {
            summary: summary("Search", Some("fn main"), Some("in src")),
            body: ToolBody::None,
            error: None,
        }
    );
    let glob = ToolDetail::Glob {
        pattern: "**/*.rs".into(),
        path: None,
        truncated: false,
    };
    assert_eq!(
        view(glob.clone(), ok("No files found")),
        ToolView {
            summary: summary("Search", Some("**/*.rs"), Some("No matches")),
            body: ToolBody::None,
            error: None,
        }
    );
    let filtered = ToolDetail::Grep {
        pattern: "todo".into(),
        path: None,
        glob: Some("*.md".into()),
        truncated: false,
    };
    assert_eq!(
        view(filtered, None).summary.note.as_deref(),
        Some("in *.md")
    );
}

#[test]
fn web_calls_are_one_line() {
    assert_eq!(
        view(
            ToolDetail::WebSearch {
                query: "gpui animation".into(),
                truncated: false,
            },
            ok("results")
        ),
        ToolView {
            summary: summary("Web search", Some("gpui animation"), None),
            body: ToolBody::None,
            error: None,
        }
    );
    assert_eq!(
        view(
            ToolDetail::WebFetch {
                url: "https://example.com".into(),
                prompt: Some("Summarize".into()),
                truncated: false,
            },
            None
        )
        .summary,
        summary("Fetch", Some("https://example.com"), None)
    );
}

#[test]
fn a_todo_list_counts_what_is_done() {
    let todo = |content: &str, status: &str| TodoItem {
        content: content.into(),
        status: status.into(),
    };
    let todos = vec![
        todo("Read the plan", "completed"),
        todo("Write the code", "in_progress"),
        todo("Test it", "pending"),
    ];
    assert_eq!(
        view(
            ToolDetail::TodoWrite {
                todos: todos.clone(),
                truncated: false,
            },
            None
        ),
        ToolView {
            summary: summary("Todos", None, Some("1 of 3 done")),
            body: ToolBody::Todos(todos),
            error: None,
        }
    );
}

#[test]
fn an_agent_call_shows_its_type_and_task() {
    assert_eq!(
        view(agent("Find the loader").unwrap(), ok("report")),
        ToolView {
            summary: summary("Agent", Some("explorer"), Some("Find the loader")),
            body: ToolBody::None,
            error: None,
        }
    );
}

#[test]
fn other_tools_show_their_name_and_input_as_json() {
    let other = tool_view(
        ActivityKind::Tool,
        "brain search",
        Some("mcp__brain__brain_search"),
        Some(&ToolDetail::Other {
            json: "{\"query\":\"gpui\",\"k\":3}".into(),
            truncated: false,
        }),
        None,
        "/work/app",
    );
    assert_eq!(
        other,
        ToolView {
            summary: summary("brain_search (brain)", None, None),
            body: ToolBody::Json("{\n  \"query\": \"gpui\",\n  \"k\": 3\n}".into()),
            error: None,
        }
    );
    // JSON cut by the helper is shown as it came; no tool name falls back to the label.
    let cut = tool_view(
        ActivityKind::Tool,
        "used Skill",
        None,
        Some(&ToolDetail::Other {
            json: "{\"a\": \"bc".into(),
            truncated: true,
        }),
        None,
        "/work/app",
    );
    assert_eq!(cut.summary.title, "used Skill");
    assert_eq!(cut.body, ToolBody::Json("{\"a\": \"bc".into()));
}

#[test]
fn a_call_without_details_is_the_old_one_line_activity() {
    let shown = tool_view(
        ActivityKind::Read,
        "src/cli.rs",
        None,
        None,
        None,
        "/work/app",
    );
    assert_eq!(
        shown,
        ToolView {
            summary: summary("read src/cli.rs", None, None),
            body: ToolBody::None,
            error: None,
        }
    );
}

#[test]
fn a_diff_copies_as_unified_diff_lines_with_a_hunk_mark_between_edits() {
    let mut diff = line_diff("a\nb\nc", "a\nx\nc");
    diff.push(DiffLine {
        sign: DiffSign::Gap,
        text: String::new(),
    });
    diff.extend(line_diff("", "new"));
    assert_eq!(diff_text(&diff), " a\n-b\n+x\n c\n@@\n+new");
    assert_eq!(diff_text(&[]), "");
}

#[test]
fn the_item_cache_forgets_everything_when_another_task_shows() {
    let mut cache = ItemCache::new(8);
    cache.show_task(Some("a"));
    cache.insert(1, "one");
    cache.show_task(Some("a"));
    assert_eq!(cache.get(1), Some(&"one"));
    cache.show_task(Some("b"));
    assert_eq!(cache.get(1), None);
    cache.insert(1, "other");
    cache.show_task(None);
    assert_eq!(cache.get(1), None);
}

#[test]
fn a_full_item_cache_forgets_what_was_used_longest_ago() {
    let mut cache = ItemCache::new(2);
    cache.show_task(Some("a"));
    for id in 1..=4 {
        cache.insert(id, id);
    }
    assert_eq!(
        cache.ids(),
        [1, 2, 3, 4],
        "up to twice the limit, it keeps all"
    );
    assert_eq!(cache.get(1), Some(&1));
    cache.insert(5, 5);
    assert_eq!(cache.ids(), [1, 5], "1 was used last, 5 is new");
    cache.clear();
    assert_eq!(cache.ids(), Vec::<i64>::new());
}

#[test]
fn drawing_fifty_thousand_rows_a_window_at_a_time_prepares_each_row_once() {
    let mut cache = ItemCache::new(CACHED_ITEMS);
    cache.show_task(Some("a"));
    let mut prepared = 0;
    for top in (0..50_000i64).step_by(5) {
        for _frame in 0..3 {
            for id in top..top + 30 {
                if cache.get(id).is_none() {
                    prepared += 1;
                    cache.insert(id, id);
                }
            }
        }
        if top % 1_000 == 0 {
            assert!(cache.ids().len() <= 2 * CACHED_ITEMS, "at {top}");
        }
    }
    assert_eq!(prepared, 50_025, "each row is prepared once");
}
