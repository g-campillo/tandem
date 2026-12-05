//! Offline seed for checking the chat with a very long conversation. It writes a small
//! project and a state folder with one conversation, `A runaway wait loop`, that holds
//! 57,301 finished tool calls: 5,000 different commands, a subagent that made the same
//! search 2,000 times and read 300 files, then the same blocked command 50,000 times in a
//! row, as a loop of Claude's once did. It starts no helper and uses no Claude subscription.
use anyhow::{Result, ensure};
use std::{fs, path::PathBuf};
use tandem_core::chat::{ActivityKind, Builder, ItemKind, ToolDetail, ToolResult};
use tandem_core::{Project, Store, new_id};

const CARGO_TOML: &str = "[package]\nname = \"seed-cli\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nclap = { version = \"4\", features = [\"derive\"] }\n";
const CLI_RS: &str = "use clap::Parser;\n\n#[derive(Parser)]\npub struct Args {\n    /// The name to greet.\n    pub name: String,\n}\n";
const MAIN_RS: &str = "mod cli;\n\nuse clap::Parser;\n\nfn main() {\n    let args = cli::Args::parse();\n    println!(\"Hello, {}!\", args.name);\n}\n";

/// How many different commands Claude runs before the loop.
const STEPS: usize = 5_000;
/// How many times the subagent repeats its search, and how many files it reads.
const SEARCHES: usize = 2_000;
const READS: usize = 300;
/// How many times the loop repeats its command.
const LOOP: usize = 50_000;
/// The command the loop repeats, and what Claude Code answered each time.
const WAIT: &str = "sleep 55; test -s /tmp/tandem-seed/tasks/build.output && tail -5 /tmp/tandem-seed/tasks/build.output";
const BLOCKED: &str = "Blocked: sleep 55 followed by test -s. Wait for the background task in the background instead.";

/// A finished call to `tool` with the tool use id `id` and the input `detail`, made by the
/// subagent call `parent` when given. It returned `output`, an error when `failed`.
fn call(
    id: String,
    tool: &str,
    parent: Option<&str>,
    detail: ToolDetail,
    output: &str,
    failed: bool,
) -> ItemKind {
    ItemKind::Activity {
        kind: ActivityKind::Tool,
        label: tool.into(),
        id: Some(id),
        tool: Some(tool.into()),
        parent: parent.map(str::to_owned),
        detail: Some(detail),
        result: Some(ToolResult {
            output: output.into(),
            is_error: failed,
            truncated: false,
        }),
    }
}

/// The input of a Bash call that runs `command`.
fn bash(command: &str) -> ToolDetail {
    ToolDetail::Bash {
        command: command.into(),
        description: None,
        truncated: false,
    }
}

/// The conversation's transcript: the user's request, the different commands, the subagent
/// and its calls, then the loop and Claude's reply. The loop comes last, as in the incident,
/// so the window opens on it.
fn items() -> Vec<ItemKind> {
    let mut items = vec![
        ItemKind::User {
            text: "Wait for the background build, then tell me how it went.".into(),
            attachments: Vec::new(),
        },
        ItemKind::Assistant {
            text: "I'll check each step, then wait for the build.".into(),
        },
    ];
    for n in 1..=STEPS {
        items.push(call(
            format!("toolu_step_{n}"),
            "Bash",
            None,
            bash(&format!("echo step {n}")),
            &format!("step {n}"),
            false,
        ));
    }
    items.push(call(
        "toolu_agent".into(),
        "Agent",
        None,
        ToolDetail::Agent {
            description: "Search the build logs".into(),
            subagent_type: Some("explorer".into()),
            truncated: false,
        },
        "Nothing new in the logs.",
        false,
    ));
    for n in 1..=SEARCHES {
        items.push(call(
            format!("toolu_search_{n}"),
            "Grep",
            Some("toolu_agent"),
            ToolDetail::Grep {
                pattern: "error".into(),
                path: Some("logs".into()),
                glob: None,
                truncated: false,
            },
            "No matches found",
            false,
        ));
    }
    for n in 1..=READS {
        items.push(call(
            format!("toolu_read_{n}"),
            "Read",
            Some("toolu_agent"),
            ToolDetail::Read {
                path: format!("logs/part-{n}.log"),
                offset: None,
                limit: None,
                truncated: false,
            },
            &format!("build step {n} finished"),
            false,
        ));
    }
    for n in 1..=LOOP {
        items.push(call(
            format!("toolu_wait_{n}"),
            "Bash",
            None,
            bash(WAIT),
            BLOCKED,
            true,
        ));
    }
    items.push(ItemKind::Assistant {
        text: "The build has not finished yet.".into(),
    });
    items
}

fn main() -> Result<()> {
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("tandem-long-chat-{}", new_id())));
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
    // Creating the task selects it, so Tandem opens with it.
    let mut task = store.create_chat_task(project.key())?;
    task.title = "A runaway wait loop".into();
    task.builder = Builder::Claude;
    store.save_chat_task(&task)?;
    let items = items();
    println!("Writing {} chat items; this takes a while.", items.len());
    for kind in &items {
        store.append_chat_item(&task.id, kind)?;
    }

    println!("project={}", project_path.display());
    println!("state_dir={}", state_path.display());
    println!(
        "Launch: TANDEM_CLAUDE_OFFLINE=1 target/debug/tandem {} --state-dir {}",
        project_path.display(),
        state_path.display()
    );
    Ok(())
}
