//! Offline seed for checking how the chat draws tool calls. It writes a small project and a
//! state folder with one conversation, `Every kind of tool call`, that holds a finished call
//! of each tool the chat has its own icon for, MCP calls, a subagent with the calls it made,
//! a tool Tandem does not know, a failed command and a call saved before calls had details.
//! It starts no helper and uses no Claude subscription.
use anyhow::{Result, ensure};
use std::{fs, path::PathBuf};
use tandem_core::chat::{ActivityKind, Builder, ItemKind, TodoItem, ToolDetail, ToolResult};
use tandem_core::{Project, Store, new_id};

const CARGO_TOML: &str = "[package]\nname = \"seed-cli\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nclap = { version = \"4\", features = [\"derive\"] }\n";
const CLI_RS: &str = "use clap::Parser;\n\n#[derive(Parser)]\npub struct Args {\n    /// The name to greet.\n    pub name: String,\n}\n";
const MAIN_RS: &str = "mod cli;\n\nuse clap::Parser;\n\nfn main() {\n    let args = cli::Args::parse();\n    println!(\"Hello, {}!\", args.name);\n}\n";

/// A finished call to `tool` with the tool use id `id` and the input `detail`, made by the
/// subagent call `parent` when given. It returned `output`, an error when `failed`.
fn call(
    id: &str,
    tool: &str,
    parent: Option<&str>,
    detail: ToolDetail,
    output: &str,
    failed: bool,
) -> ItemKind {
    ItemKind::Activity {
        kind: ActivityKind::Tool,
        label: tool.into(),
        id: Some(id.into()),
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

/// The input of a tool without a shape of its own, as JSON text.
fn other(json: &str) -> ToolDetail {
    ToolDetail::Other {
        json: json.into(),
        truncated: false,
    }
}

/// The conversation's transcript: the user's question, a call of each kind, the subagent's
/// calls after its own, the old call and Claude's reply.
fn items() -> Vec<ItemKind> {
    vec![
        ItemKind::User {
            text: "Show me each kind of tool call.".into(),
            attachments: Vec::new(),
        },
        call(
            "toolu_01",
            "Bash",
            None,
            ToolDetail::Bash {
                command: "cargo test --quiet".into(),
                description: Some("Run the tests".into()),
                truncated: false,
            },
            "running 3 tests\n...\ntest result: ok. 3 passed; 0 failed",
            false,
        ),
        call(
            "toolu_02",
            "Read",
            None,
            ToolDetail::Read {
                path: "src/cli.rs".into(),
                offset: None,
                limit: None,
                truncated: false,
            },
            CLI_RS,
            false,
        ),
        call(
            "toolu_03",
            "Grep",
            None,
            ToolDetail::Grep {
                pattern: "Args".into(),
                path: Some("src".into()),
                glob: None,
                truncated: false,
            },
            "Found 2 files\nsrc/cli.rs\nsrc/main.rs",
            false,
        ),
        call(
            "toolu_04",
            "Glob",
            None,
            ToolDetail::Glob {
                pattern: "src/**/*.rs".into(),
                path: None,
                truncated: false,
            },
            "src/cli.rs\nsrc/main.rs",
            false,
        ),
        call(
            "toolu_05",
            "Edit",
            None,
            ToolDetail::Edit {
                path: "src/main.rs".into(),
                old: "    println!(\"Hello, {}!\", args.name);".into(),
                new: "    println!(\"Hi, {}!\", args.name);".into(),
                replace_all: false,
                truncated: false,
            },
            "The file src/main.rs has been updated.",
            false,
        ),
        call(
            "toolu_06",
            "Write",
            None,
            ToolDetail::Write {
                path: "tests/cli.rs".into(),
                content: "#[test]\nfn greets() {}\n".into(),
                truncated: false,
            },
            "File created successfully at: tests/cli.rs",
            false,
        ),
        call(
            "toolu_07",
            "WebSearch",
            None,
            ToolDetail::WebSearch {
                query: "clap derive bool flag".into(),
                truncated: false,
            },
            "1. clap::Arg - docs.rs",
            false,
        ),
        call(
            "toolu_08",
            "WebFetch",
            None,
            ToolDetail::WebFetch {
                url: "https://docs.rs/clap".into(),
                prompt: None,
                truncated: false,
            },
            "clap is a command line argument parser.",
            false,
        ),
        call(
            "toolu_09",
            "TodoWrite",
            None,
            ToolDetail::TodoWrite {
                todos: vec![
                    TodoItem {
                        content: "Add the flag".into(),
                        status: "completed".into(),
                    },
                    TodoItem {
                        content: "Print JSON".into(),
                        status: "in_progress".into(),
                    },
                ],
                truncated: false,
            },
            "Todos have been modified successfully.",
            false,
        ),
        call(
            "toolu_10",
            "mcp__brain__brain_search",
            None,
            other(r#"{"query":"clap json flag","k":3}"#),
            "[id 12] Clap flags",
            false,
        ),
        call(
            "toolu_11",
            "ListMcpResourcesTool",
            None,
            other(r#"{"server":"brain"}"#),
            "[]",
            false,
        ),
        call(
            "toolu_12",
            "Agent",
            None,
            ToolDetail::Agent {
                description: "Find where Args is parsed".into(),
                subagent_type: Some("Explore".into()),
                truncated: false,
            },
            "Args is parsed in src/main.rs.",
            false,
        ),
        call(
            "toolu_13",
            "Read",
            Some("toolu_12"),
            ToolDetail::Read {
                path: "src/main.rs".into(),
                offset: None,
                limit: None,
                truncated: false,
            },
            MAIN_RS,
            false,
        ),
        call(
            "toolu_14",
            "Grep",
            Some("toolu_12"),
            ToolDetail::Grep {
                pattern: "parse".into(),
                path: None,
                glob: None,
                truncated: false,
            },
            "src/main.rs:6:    let args = cli::Args::parse();",
            false,
        ),
        call(
            "toolu_15",
            "mcp__brain__brain_get",
            Some("toolu_12"),
            other(r#"{"id":12}"#),
            "Clap flags",
            false,
        ),
        call(
            "toolu_16",
            "Skill",
            None,
            other(r#"{"skill":"commit"}"#),
            "Launching skill: commit",
            false,
        ),
        call(
            "toolu_17",
            "LSP",
            None,
            other(r#"{"operation":"hover","file":"src/cli.rs","line":5}"#),
            "pub name: String",
            false,
        ),
        call(
            "toolu_18",
            "SomeNewTool",
            None,
            other(r#"{"anything":true}"#),
            "done",
            false,
        ),
        call(
            "toolu_19",
            "Bash",
            None,
            ToolDetail::Bash {
                command: "cargo build --offline".into(),
                description: Some("Build offline".into()),
                truncated: false,
            },
            "error: no matching package named clap found",
            true,
        ),
        // A call saved before calls had details.
        ItemKind::activity(ActivityKind::Command, "ls src"),
        ItemKind::Assistant {
            text: "That is every kind of tool call.".into(),
        },
    ]
}

fn main() -> Result<()> {
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("tandem-tool-calls-{}", new_id())));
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
    task.title = "Every kind of tool call".into();
    task.builder = Builder::Claude;
    store.save_chat_task(&task)?;
    for kind in items() {
        store.append_chat_item(&task.id, &kind)?;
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
