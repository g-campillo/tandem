//! Offline seed for checking the chat panel and the Agents view by hand. It writes a small
//! project and a state folder with ten tasks: one in Plan, whose first message has
//! Cargo.toml and src/cli.rs attached and whose transcript has a reply with fenced code; one
//! in a guided Build with stored guidance for its first step at all three help levels
//! (selected); one guided step whose Beginner guidance replaces a line; one guided command
//! step; one whose first step Claude did in a takeover, with the three changed files waiting
//! for Keep or Undo; one guided build with every step finished, waiting for its final check;
//! one finished task with its Task complete card; and three short conversations, so the
//! sidebar lists more than eight, the last with a subagent's call and the two calls it made.
//! A second project, `project-b`, has one conversation where Claude builds, and a third,
//! `missing`, has a conversation but no folder. It starts no helper and uses no Claude
//! subscription.
use anyhow::{Result, ensure};
use std::{fs, path::PathBuf};
use tandem_core::chat::{
    ActivityKind, Attachment, AttachmentKind, BreakdownItem, Builder, ChangeSet, ChangeSetStatus,
    ChatTask, Decision, EditAction, EditLocation, FileChange, Guidance, HelpLevel, ItemKind, Mode,
    Phase, Placement, Plan, PlanStep, StepKind, TakeoverScope, ToolDetail, ToolResult,
};
use tandem_core::takeover::Snapshot;
use tandem_core::{Project, Store, new_id, now_ms};

const CARGO_TOML: &str = "[package]\nname = \"seed-cli\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nclap = { version = \"4\", features = [\"derive\"] }\n";
const CLI_RS: &str = "use clap::Parser;\n\n#[derive(Parser)]\npub struct Args {\n    /// The name to greet.\n    pub name: String,\n}\n";
const MAIN_RS: &str = "mod cli;\n\nuse clap::Parser;\n\nfn main() {\n    let args = cli::Args::parse();\n    println!(\"Hello, {}!\", args.name);\n}\n";
/// `src/cli.rs` after Claude's takeover of step 1: the same file with the `json` flag.
const CLI_RS_WITH_JSON: &str = "use clap::Parser;\n\n#[derive(Parser)]\npub struct Args {\n    /// The name to greet.\n    pub name: String,\n    /// Print the result as JSON.\n    #[arg(long)]\n    pub json: bool,\n}\n";
const JSON_RS: &str = "/// The greeting as a JSON object.\npub fn greeting(name: &str) -> String {\n    format!(\"{{\\\"greeting\\\":\\\"Hello, {name}!\\\"}}\")\n}\n";

fn step(kind: StepKind, target: &str, summary: &str) -> PlanStep {
    PlanStep {
        kind,
        target: target.into(),
        summary: summary.into(),
        language: "rust".into(),
    }
}

fn part(part: &str, explanation: &str) -> BreakdownItem {
    BreakdownItem {
        part: part.into(),
        explanation: explanation.into(),
    }
}

/// Beginner guidance for the first step: add the `json` field to `Args` in src/cli.rs.
fn beginner_step_guidance() -> Guidance {
    Guidance {
        step: 0,
        level: HelpLevel::Beginner,
        summary: "Add a `json` flag field to the Args struct.".into(),
        why: "clap turns each field of the struct into a command-line flag, so a bool field named json becomes --json.".into(),
        code: Some("    #[arg(long)]\n    json: bool,".into()),
        pseudocode: None,
        command: None,
        breakdown: vec![
            part(
                "#[arg(long)]",
                "An attribute that tells clap to accept this field as a long flag, written --json.",
            ),
            part("json", "The field's name. clap uses it as the flag's name."),
            part(
                "bool",
                "The field's type: false unless --json is given, then true.",
            ),
            part(
                ",",
                "Ends the field. Rust allows a comma after the last field of a struct too.",
            ),
        ],
        path: Some("src/cli.rs".into()),
        anchor: None,
        where_: None,
        location: Some(EditLocation {
            action: EditAction::Insert,
            line: 6,
            end_line: None,
            anchor: "pub name: String,".into(),
            placement: Placement::After,
        }),
    }
}

/// Intermediate guidance for the same step: pseudocode, and the place in words.
fn intermediate_step_guidance() -> Guidance {
    Guidance {
        step: 0,
        level: HelpLevel::Intermediate,
        summary: "Add a boolean `json` flag to Args.".into(),
        why: "clap derives a command-line flag from each field of the struct.".into(),
        code: None,
        pseudocode: Some(
            "add a field named json of type bool\nmark it as a long flag with the arg attribute"
                .into(),
        ),
        command: None,
        breakdown: vec![
            part("arg", "The attribute clap reads to configure a field."),
            part(
                "#[arg(long)]",
                "Rust's attribute syntax: it annotates the item that follows.",
            ),
            part(
                "struct",
                "Args is a struct, a type made of named fields that belong together. The new json field goes inside its braces, after the name field already there.",
            ),
            part(
                "pub",
                "The existing fields are marked pub so that main.rs can read them. Mark json the same way, or main.rs cannot see whether the user gave the flag.",
            ),
            part(
                "bool",
                "A flag that is either given or not is a bool. clap sets the field to true when --json is on the command line and leaves it false otherwise.",
            ),
            part(
                "--json",
                "This is how the user writes the new flag. clap builds its name from the field: a long flag is two dashes followed by the field's own name.",
            ),
            part(
                "derive",
                "The #[derive(Parser)] line above Args asks clap to write the parsing code for you. It reads every field, so the new one needs no code of its own.",
            ),
            part(
                "Parser",
                "Parser is the clap trait that the derive implements for Args. It provides Args::parse(), which main.rs already calls to read the command line.",
            ),
        ],
        path: Some("src/cli.rs".into()),
        anchor: None,
        where_: Some("in `src/cli.rs`, inside `struct Args`, after the `name` field".into()),
        location: None,
    }
}

/// Expert guidance for the same step: a short description and the place in words.
fn expert_step_guidance() -> Guidance {
    Guidance {
        step: 0,
        level: HelpLevel::Expert,
        summary: "Add a `json: bool` long flag to Args.".into(),
        why: "clap derives flags from fields.".into(),
        code: None,
        pseudocode: None,
        command: None,
        breakdown: Vec::new(),
        path: Some("src/cli.rs".into()),
        anchor: None,
        where_: Some("in `src/cli.rs`, inside `struct Args`".into()),
        location: None,
    }
}

/// Beginner guidance that replaces one line: the doc comment of `name` in src/cli.rs.
fn update_line_guidance() -> Guidance {
    Guidance {
        step: 0,
        level: HelpLevel::Beginner,
        summary: "Replace the doc comment above `name`.".into(),
        why: "clap prints a field's doc comment as that flag's help text.".into(),
        code: Some("    /// The name of the person to greet.".into()),
        pseudocode: None,
        command: None,
        breakdown: vec![part(
            "///",
            "Starts a doc comment. clap shows it as the flag's help text.",
        )],
        path: Some("src/cli.rs".into()),
        anchor: None,
        where_: None,
        location: Some(EditLocation {
            action: EditAction::Update,
            line: 5,
            end_line: None,
            anchor: "/// The name to greet.".into(),
            placement: Placement::After,
        }),
    }
}

/// Beginner guidance for a command step: run the tests.
fn command_guidance() -> Guidance {
    Guidance {
        step: 0,
        level: HelpLevel::Beginner,
        summary: "Run the project's tests.".into(),
        why: "The tests show whether the change works before you go on.".into(),
        code: None,
        pseudocode: None,
        command: Some("cargo test --quiet".into()),
        breakdown: vec![
            part("cargo", "Rust's build tool and package manager."),
            part(
                "test",
                "The subcommand that builds the project and runs its tests.",
            ),
            part(
                "--quiet",
                "Prints one line per test binary instead of one per test.",
            ),
        ],
        path: None,
        anchor: None,
        where_: None,
        location: None,
    }
}

/// Creates a guided build at the first step of `plan`, stores `guidance` after checking
/// each against its step, and starts the transcript as a guided build does.
fn seed_guided_task(
    store: &mut Store,
    project: &Project,
    title: &str,
    plan: &Plan,
    guidance: &[Guidance],
) -> Result<ChatTask> {
    let mut task = store.create_chat_task(project.key())?;
    task.title = title.into();
    task.phase = Phase::Build;
    task.mode = Mode::Guided;
    task.current_step = 0;
    task.plan = Some(plan.clone());
    store.save_chat_task(&task)?;
    for guidance in guidance {
        guidance.check(&plan.steps[guidance.step])?;
        store.save_chat_guidance(&task.id, guidance)?;
    }
    for kind in [
        ItemKind::Plan { plan: plan.clone() },
        ItemKind::Notice {
            text: "You are building this. Claude guides each step.".into(),
        },
    ] {
        store.append_chat_item(&task.id, &kind)?;
    }
    Ok(task)
}

/// Creates a guided build of `plan` with every step finished, in `phase`: Build shows the
/// final check card, Done the Task complete card.
fn seed_finished_task(
    store: &mut Store,
    project: &Project,
    title: &str,
    plan: &Plan,
    phase: Phase,
) -> Result<ChatTask> {
    let mut task = store.create_chat_task(project.key())?;
    task.title = title.into();
    task.phase = phase;
    task.mode = Mode::Guided;
    task.current_step = plan.steps.len();
    task.plan = Some(plan.clone());
    store.save_chat_task(&task)?;
    let mut items = vec![
        ItemKind::Plan { plan: plan.clone() },
        ItemKind::Notice {
            text: "You are building this. Claude guides each step.".into(),
        },
    ];
    if phase == Phase::Done {
        items.push(ItemKind::Notice {
            text: "Task complete.".into(),
        });
    }
    for kind in items {
        store.append_chat_item(&task.id, &kind)?;
    }
    Ok(task)
}

/// Plays Claude's takeover of step 1 for real: snapshots the project into the state
/// folder, modifies `src/cli.rs`, creates `src/json.rs` and deletes `src/main.rs`, then
/// records the diff as a change set waiting for review.
fn seed_takeover(store: &mut Store, project: &Project, task_id: &str) -> Result<ChangeSet> {
    let id = new_id();
    let snapshot = Snapshot::capture(project, &store.directory.join("takeover").join(&id))?;
    fs::write(project.root.join("src/cli.rs"), CLI_RS_WITH_JSON)?;
    fs::write(project.root.join("src/json.rs"), JSON_RS)?;
    fs::remove_file(project.root.join("src/main.rs"))?;
    let files: Vec<FileChange> = snapshot
        .diff(project)?
        .into_iter()
        .map(|change| FileChange {
            path: change.path,
            kind: change.kind,
            decision: Decision::Undecided,
            after_hash: change.after_hash,
            undoable: change.undoable,
        })
        .collect();
    ensure!(
        files.len() == 3,
        "The seeded takeover should change three files, not {}.",
        files.len()
    );
    let set = ChangeSet {
        id,
        task_id: task_id.into(),
        scope: TakeoverScope::Step(0),
        status: ChangeSetStatus::Review,
        files,
        created_at_ms: now_ms(),
    };
    store.save_change_set(&set)?;
    Ok(set)
}

/// Creates a conversation titled `title` in the project `key`, with `messages` as the
/// user's and Claude's turns, alternating.
fn seed_conversation(
    store: &mut Store,
    key: &str,
    title: &str,
    builder: Builder,
    messages: &[&str],
) -> Result<ChatTask> {
    let mut task = store.create_chat_task(key)?;
    task.title = title.into();
    task.builder = builder;
    store.save_chat_task(&task)?;
    for (index, text) in messages.iter().enumerate() {
        let text = (*text).into();
        let kind = if index % 2 == 0 {
            ItemKind::user(text)
        } else {
            ItemKind::Assistant { text }
        };
        store.append_chat_item(&task.id, &kind)?;
    }
    Ok(task)
}

/// Adds a finished subagent to the conversation `task_id`: its Agent call, the Grep and
/// Read calls it made, and Claude's answer after it.
fn seed_subagent(store: &mut Store, task_id: &str) -> Result<()> {
    let result = |output: &str| {
        Some(ToolResult {
            output: output.into(),
            is_error: false,
            truncated: false,
        })
    };
    for kind in [
        ItemKind::Activity {
            kind: ActivityKind::Tool,
            label: "Agent".into(),
            id: Some("toolu_seed_a".into()),
            tool: Some("Agent".into()),
            parent: None,
            detail: Some(ToolDetail::Agent {
                description: "Find where Args is parsed".into(),
                subagent_type: Some("explorer".into()),
                truncated: false,
            }),
            result: result("Args is parsed once, in src/main.rs."),
        },
        ItemKind::Activity {
            kind: ActivityKind::Search,
            label: "Args::parse".into(),
            id: Some("toolu_seed_g".into()),
            tool: Some("Grep".into()),
            parent: Some("toolu_seed_a".into()),
            detail: Some(ToolDetail::Grep {
                pattern: "Args::parse".into(),
                path: Some("src".into()),
                glob: None,
                truncated: false,
            }),
            result: result("src/main.rs:6:    let args = cli::Args::parse();"),
        },
        ItemKind::Activity {
            kind: ActivityKind::Read,
            label: "src/main.rs".into(),
            id: Some("toolu_seed_r".into()),
            tool: Some("Read".into()),
            parent: Some("toolu_seed_a".into()),
            detail: Some(ToolDetail::Read {
                path: "src/main.rs".into(),
                offset: None,
                limit: None,
                truncated: false,
            }),
            result: result(MAIN_RS),
        },
        ItemKind::Assistant {
            text: "The derive writes Args::parse for you; main calls it once.".into(),
        },
    ] {
        store.append_chat_item(task_id, &kind)?;
    }
    Ok(())
}

/// Writes the second project, `project-b`, with one conversation where Claude builds, and
/// a conversation of the project `missing`, whose folder is never created.
fn seed_other_projects(store: &mut Store, root: &std::path::Path) -> Result<()> {
    let missing = root.canonicalize()?.join("missing");
    seed_conversation(
        store,
        &missing.to_string_lossy(),
        "Fix the build on Linux",
        Builder::Me,
        &["The build fails on Linux with a linker error."],
    )?;
    let project_b = root.join("project-b");
    fs::create_dir_all(project_b.join("src"))?;
    fs::write(project_b.join("Cargo.toml"), CARGO_TOML)?;
    fs::write(project_b.join("src/main.rs"), MAIN_RS)?;
    let project_b = Project::open(&project_b)?;
    seed_conversation(
        store,
        project_b.key(),
        "Add a README",
        Builder::Claude,
        &[
            "Add a README that says how to run the CLI.",
            "I added README.md with the build and run commands.",
        ],
    )?;
    Ok(())
}

fn main() -> Result<()> {
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("tandem-chat-ui-{}", new_id())));
    ensure!(
        !root.exists(),
        "Refusing to overwrite {}; give a folder that does not exist yet.",
        root.display()
    );
    let project_path = root.join("project");
    let state_path = root.join("state");
    fs::create_dir_all(project_path.join("src"))?;
    fs::create_dir_all(&state_path)?;
    fs::write(project_path.join("Cargo.toml"), CARGO_TOML)?;
    fs::write(project_path.join("src/cli.rs"), CLI_RS)?;
    fs::write(project_path.join("src/main.rs"), MAIN_RS)?;

    let project = Project::open(&project_path)?;
    let mut store = Store::open(&state_path)?;
    // First, so the seed project is the newest and the sidebar lists it at the top.
    seed_other_projects(&mut store, &root)?;
    let mut task = store.create_chat_task(project.key())?;
    let plan = Plan {
        goal: "Print results as JSON when --json is set".into(),
        done_when: vec![
            "Output parses as JSON".into(),
            "Old output is unchanged".into(),
        ],
        steps: vec![
            step(StepKind::EditFile, "src/cli.rs", "Add `json` to Args"),
            step(StepKind::EditFile, "src/main.rs", "Print JSON in run()"),
            step(StepKind::CreateFile, "tests/cli.rs", "Add a test"),
            step(StepKind::RunCommand, "cargo test", "Run the tests"),
        ],
    }
    .normalized()?;
    task.title = "Add a --json flag to the CLI".into();
    task.phase = Phase::Plan;
    task.plan = Some(plan.clone());
    store.save_chat_task(&task)?;
    let attachments = ["Cargo.toml", "src/cli.rs"]
        .map(|file| Attachment {
            path: project.root.join(file).to_string_lossy().into_owned(),
            kind: AttachmentKind::Text,
        })
        .to_vec();
    for kind in [
        ItemKind::User {
            text: "Add a --json flag to the CLI".into(),
            attachments,
        },
        ItemKind::activity(ActivityKind::Read, "src/cli.rs"),
        ItemKind::activity(ActivityKind::Search, "\"clap bool flag\""),
        ItemKind::Assistant {
            text: "Should --json also change error output?".into(),
        },
        ItemKind::user("No, only results."),
        ItemKind::Assistant {
            text: "Then the flag is one field, and you can try it like this:\n\n```rust\n#[arg(long)]\njson: bool,\n```\n\n```shell\ncargo run -- World --json\n```".into(),
        },
        ItemKind::Plan { plan: plan.clone() },
        ItemKind::Assistant {
            text: "Here is the plan. Review it and pick how you want to build it.".into(),
        },
    ] {
        store.append_chat_item(&task.id, &kind)?;
    }

    let beginner = beginner_step_guidance();
    ensure!(
        beginner.located(&plan.steps[0], Some(CLI_RS))? == beginner.location,
        "The seeded location should match src/cli.rs."
    );
    let build = seed_guided_task(
        &mut store,
        &project,
        "Add a --json flag to the CLI (guided)",
        &plan,
        &[
            beginner,
            intermediate_step_guidance(),
            expert_step_guidance(),
        ],
    )?;

    let update_plan = Plan {
        goal: "Make the help text of name clearer".into(),
        done_when: vec!["--help shows the new text".into()],
        steps: vec![step(
            StepKind::EditFile,
            "src/cli.rs",
            "Reword the doc comment of `name`",
        )],
    }
    .normalized()?;
    let update = update_line_guidance();
    ensure!(
        update.located(&update_plan.steps[0], Some(CLI_RS))? == update.location,
        "The seeded location should match src/cli.rs."
    );
    seed_guided_task(
        &mut store,
        &project,
        "Reword the name help text (update a line)",
        &update_plan,
        &[update],
    )?;

    let command_plan = Plan {
        goal: "See the tests pass".into(),
        done_when: vec!["cargo test passes".into()],
        steps: vec![step(
            StepKind::RunCommand,
            "cargo test --quiet",
            "Run the tests",
        )],
    }
    .normalized()?;
    seed_guided_task(
        &mut store,
        &project,
        "Run the tests (a command step)",
        &command_plan,
        &[command_guidance()],
    )?;

    seed_finished_task(
        &mut store,
        &project,
        "Add a --json flag to the CLI (all steps finished)",
        &plan,
        Phase::Build,
    )?;
    seed_finished_task(
        &mut store,
        &project,
        "Add a --json flag to the CLI (done)",
        &plan,
        Phase::Done,
    )?;

    let mut takeover = store.create_chat_task(project.key())?;
    takeover.title = "Add a --json flag to the CLI (Claude did step 1)".into();
    takeover.phase = Phase::Build;
    takeover.mode = Mode::Guided;
    takeover.current_step = 1;
    takeover.plan = Some(plan.clone());
    store.save_chat_task(&takeover)?;
    let set = seed_takeover(&mut store, &project, &takeover.id)?;
    for kind in [
        ItemKind::Plan { plan },
        ItemKind::Notice {
            text: "Step 1 done: Added the json flag to Args.".into(),
        },
        ItemKind::Changes { change_set: set.id },
    ] {
        store.append_chat_item(&takeover.id, &kind)?;
    }
    // With these the project has ten conversations: the sidebar shows the newest eight, the
    // selected guided build after them, and "Show all (10)".
    let mut explain = None;
    for (title, question) in [
        ("Rename the binary", "Rename the binary to greet."),
        ("Add a --version flag", "Add a --version flag."),
        (
            "Explain the clap derive",
            "How does the clap derive read Args?",
        ),
    ] {
        let task = seed_conversation(&mut store, project.key(), title, Builder::Me, &[question])?;
        if title == "Explain the clap derive" {
            explain = Some(task);
        }
    }
    if let Some(explain) = explain {
        seed_subagent(&mut store, &explain.id)?;
    }
    // Creating a task selects it; the guided build stays the one Tandem opens with.
    store.select_chat_task(project.key(), &build.id)?;

    println!("project={}", project_path.display());
    println!("state_dir={}", state_path.display());
    println!(
        "Launch: TANDEM_CLAUDE_OFFLINE=1 target/debug/tandem {} --state-dir {}",
        project_path.display(),
        state_path.display()
    );
    Ok(())
}
