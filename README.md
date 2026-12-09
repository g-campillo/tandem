# Tandem

Tandem is a code editor written in Rust with a Claude chat. It has two views: the **Agents view** shows your projects and their conversations beside the chat, and the **Code view** shows the editor with the same chat beside the code. The chat walks you through a feature from discussion to plan to build. Or let Claude do the work: each conversation says who builds, you or Claude. You can write the code yourself, with Claude's guidance at the help level you choose, or hand one step, or the rest of the plan, to Claude and then keep or undo each file it changed.

Claude runs through Claude Code on your own Claude subscription. Tandem never asks for or uses an API key.

## Requirements

- macOS on Apple Silicon.
- Node.js 20 or newer. Tandem looks for it on `PATH`, in nvm's installs, and in Homebrew's `/opt/homebrew/bin` and `/usr/local/bin`.
- Claude Code signed in with a Claude subscription: run `claude auth login`. If you do not have the `claude` command, Tandem shows the same command for the copy of Claude Code it ships with, in the chat panel and in Settings (⌘,).
- For development: Rust 1.100.0, which `rust-toolchain.toml` selects. If `cargo` is not on your `PATH`, use `~/.cargo/bin/cargo` as below.

## Run in development

Install the Claude helper's packages once (and again whenever `crates/tandem-claude/helper/package-lock.json` changes), then run the editor on a project folder from the repository root:

```sh
(cd crates/tandem-claude/helper && npm ci)
~/.cargo/bin/cargo run -p tandem -- /path/to/project
```

If Tandem can’t start (a missing folder, an unreadable state folder), it says why in an alert, or on stderr when started from Terminal.

`~/.cargo/bin/cargo run -p tandem -- --runtime-status` prints which helper and which Node.js Tandem would use, without opening a window.

Tandem keeps its state (open tabs, drafts, chat tasks) in `~/Library/Application Support/Tandem/workspace`, the same folder an installed release uses. This build upgrades that database to schema 6, which older releases cannot open. Add `--state-dir /some/folder` to keep a separate development profile.

## Agents view

Tandem opens in the Agents view. Your projects are on the left, each with its conversations, newest first. The selected conversation is in the middle.

- **Open folder…** (the folder icon above the projects, or ⌘O) opens a project and shows its conversation. The **+** beside a project starts a new conversation in that project.
- A new conversation asks who builds: **Claude builds** or **I build**. Your last choice is selected.
- A project lists its newest eight conversations. **Show all** lists the others, and **Show fewer** hides them again.
- A spinner after a conversation shows that Claude works in it; a dot in the warning colour shows that it waits for you, on a permission card or Claude's questions.
- The **Agents | Code** switch in the title bar, or ⌘E, shows the Code view: the editor for the selected conversation's project, with the same conversation in the chat pane. ⌘E again shows the Agents view.
- **Open file** on a step card switches to the Code view and opens the file.
- A project whose folder is gone shows `Folder not found`. Its conversations still show, and its Code view says `Can’t find <path>. It may have been moved or deleted.` with an **Open folder…** button.
- The sidebar is on the left. Settings → **Appearance** → **Agents view** → **Agents sidebar** puts it on the right.
- **Terminal.** The terminal icon at the right of the title bar, ⌃` or ⌘J shows a shell in the selected project's folder beside the conversation. Each project has its own shell, separate from the Code view's terminal. It keeps running while the pane is hidden, in the Code view and while another project shows. It ends with the pane's bin (**Stop terminal**), when its project moves to a window of its own, or when the window closes; when a command runs, Tandem asks first. Drag the pane's left edge to resize it, from 320 points to half the window; a double click returns it to 480. Every window and the next launch keep the width; the pane itself starts hidden.
- The conversation is a column in the middle of the window, at most 760 points wide. Settings → **Appearance** → **Agents view** → **Chat width** makes it **Narrow** (640), **Medium** (760), **Wide** (1000) or **Full**, which uses the whole middle of the window and grows with it. The wheel scrolls the conversation anywhere in the middle, beside the column too.

The main window shows every project. A project can also have a window of its own, which shows only that project:

- **Open in new window**, the icon beside a project in the main window, opens that project in a window of its own.
- **File → Open Folder in New Window…** (⌥⌘O) asks for a folder and opens it in a window of its own.
- A folder argument, as in `cargo run` above or `tandem FOLDER`, opens that project in a window of its own, in the Code view.

A project is in one window at a time. In the main window, a project that has a window of its own shows a window icon after its name, and a click on it brings that window to the front. When that window closes, the mark goes away and the main window shows the project's conversations again. **File → Show Main Window** (⇧⌘N) brings the main window to the front, or opens it when it is closed. Each window has its own view and its own conversation, and ⌘E switches the view of the window in front.

When Tandem starts again, it reopens the windows that were open at quit, each in its view and with its conversation. A start with a folder argument opens only that project's window.

## How a task works

1. **Discuss.** Describe the feature in the chat. Claude reads your code, searches the web when it needs to, and asks questions. It does not change files, unless Permissions is set to Bypass and you ask it to.
2. **Plan.** Claude proposes a plan card: the goal, the "done when" criteria, and small numbered steps, each one file to create, one edit, or one command. Ask for changes until it is right, then choose **I’ll write it** or **You do it**.
3. **Build.** The chat's **Step** tab shows the active step with guidance: what to do, why, where, and code or pseudocode you can copy. Point at a part of the code, or press **Explain the parts**, to see what it does. Write it, then press **Check my work** (⌥⌘C); the **Chat** tab keeps the step's title and this button in a bar above the message box. A pass moves on to the next step.
4. **Hand over when you want.** **Do it for me** lets Claude do the active step; **Build the rest for me** lets it do every remaining step.
5. **Done.** After the last step, Claude checks the task against its "done when" criteria. When they are met, a **Task complete** card shows the goal and what the task took. In a git project it offers **Commit** and **Commit & push**: Claude reviews the changes, writes the message following the repository's conventions and your `CLAUDE.md`, and runs git, asking first as your Permissions setting says. **Close conversation** marks the conversation closed and keeps its chat open.

**Who builds.** The **Who builds** button under the message box chooses **I build** (the steps above) or **Claude builds**. When **Claude builds** is chosen, Claude does the work as in Claude Code: it edits the project's files directly and runs commands as your Permissions setting says. There is no plan, no step card and no Keep or Undo; use git to undo its changes. A change applies from the next message.

## Editor commands

The editor uses VS Code's macOS shortcuts: ⌘/ comments a line, ⌥↑/⌥↓ move it, ⌘D adds the next occurrence to the selection, ⌃G goes to a line, ⌘B and ⌥⌘B hide the file explorer and the chat. The search field in the title bar (or ⌘P) finds a file by name, and typing `>` there (or ⇧⌘P) lists every command with its shortcut. The full table is in [docs/tandem/local-use.md](docs/tandem/local-use.md).

With language tools on, the editor works like an IDE, in every language whose language server offers the feature. The completion list shows an icon for each kind of entry and the selected entry's documentation, adds the import an entry needs, and offers snippets; Tab moves between a snippet's placeholders, and Settings → **Editor** → **Reveal snippets folder** opens the folder for your own. Parameter hints show the signature of the call you are typing, and ⌥↑ and ⌥↓ its other signatures; ⌘K ⌘I shows the tooltip of the name at the cursor. F2 renames a symbol, ⌥↵ opens Quick Fix (⌘. stays Stop Claude), ⇧⌥O organizes imports, and Settings → **Editor** turns on format on save. The other uses of the symbol under the cursor are highlighted, and type and parameter-name hints are shown at the end of the line. The **Outline** at the bottom of the Explorer lists the open file's symbols, ⌘T finds a symbol in the project, ⌘F12 goes to an implementation and ⇧⌥H shows the call hierarchy. Brackets and quotes close as you type, and so do tags in HTML, JSX/TSX, Vue and Svelte.

## Language tools

Completion, hover, go to definition, references, symbols, formatting and the Problems list come from language servers already installed on your Mac. Tandem never installs them: Settings (⌘,) → **Language tools** shows what it found and, for anything missing, the exact command to install it. Each language's tools stay off until you trust the project and enable them, because they run with your user permissions. Their caches live in Tandem's state folder, not in the project.

| Files | Server | Install |
| --- | --- | --- |
| Rust | rust-analyzer from the project's toolchain | `rustup component add rust-analyzer` |
| Python | Pyright | `npm install -g pyright` |
| Java | jdtls on Java 21 or newer | `brew install jdtls`, `brew install openjdk@21` |
| Swift | SourceKit-LSP from Xcode or the Command Line Tools; Xcode projects also need xcode-build-server | `xcode-select --install`, `brew install xcode-build-server` |
| JavaScript, TypeScript, JSX, TSX | the project's TypeScript 7 (tsgo), or typescript-language-server with the project's TypeScript 6 or older; else the global TypeScript | `npm install -g typescript`, `npm install -g typescript-language-server` |
| Vue | @vue/language-server with typescript-language-server and the project's TypeScript 6 or older, else a global TypeScript 6 or older | `npm install -g @vue/language-server`, `npm install -g typescript-language-server` |
| Svelte | svelte-language-server | `npm install -g svelte-language-server` |
| HTML, CSS, SCSS, Less, JSON | vscode-langservers-extracted | `npm install -g vscode-langservers-extracted` |

Some projects need generated or downloaded files before their language server sees the whole project. Tandem handles what it can and says what it cannot:

- **Rust:** rust-analyzer runs the build scripts and proc macros of the project and its dependencies, as `cargo build` would, so serde-style derived code is known. It works offline from what Cargo has already downloaded and never edits `Cargo.lock`.
- **Python:** Pyright also looks for packages in `src/`, as the `pyright` command does.
- **Java:** jdtls imports Maven and Gradle projects offline, so their libraries resolve only after a build downloaded them. Settings names the Maven dependencies that are missing and the command to fetch them, or asks for one Gradle build. In a folder without Maven or Gradle, Tandem points jdtls at the project's Java files so it finds the source folders.
- **Swift:** an Xcode project needs a `buildServer.json`. Build once in Xcode, with `xcodebuild` (any `-derivedDataPath` inside the project works) or through XcodeBuildMCP, then enable Swift: Tandem writes `buildServer.json` for the newest build, reads that build's logs for the compiler flags, and hides the file from Git through `.git/info/exclude`. It also finds an Xcode project one folder down, and replaces a `buildServer.json` whose build folder was deleted. A build that compiled nothing leaves no flags; the Swift card in Settings → **Language tools** then says so and asks you to build the app once (a clean build if it is up to date).
- **Vue and Nuxt:** TypeScript files load Vue's TypeScript plugin, so they can import `.vue` files. In a Nuxt project the Vue tools run `nuxt prepare` when they start and whenever a file is added or removed in an auto-import folder (components, composables, utils, pages, server, shared).
- **SvelteKit:** the Svelte tools run `svelte-kit sync` when they start and whenever a file is added or removed under `src/routes` or `src/params`, so each route's `./$types` is current.

Vue files are highlighted with the HTML grammar.

## Look and fonts

Settings (⌘,) opens in a resizable window of its own: a search box and the pages (**Claude**, **Appearance**, **Fonts**, **Editor**, **Language tools**, **About**) on the left, and the open page's settings in cards, one per row, on the right. **Appearance** has a window opacity slider (30–100%; it fades the window’s backgrounds, not its text, so you can see what is behind it) and a blur strength slider for what shows through (0 turns the blur off), or a switch that turns the blur on or off where the Mac cannot set its strength; macOS **Reduce transparency** makes the window opaque. **Fonts** starts with a card of two defaults, a text and a code font (the system font and FiraCode Nerd Font, both 13 px with ligatures), then has a card for each area: the interface, the editor, the terminal, chat text, chat code and the file explorer. Each area follows one of the defaults unless you set its own font, size or ligatures; the first entry of each of its menus, such as `Default (13 px)`, follows the default again, and so does **Reset font, size and ligatures** under its card. A font that is not installed is replaced by Menlo or the system font. Everything applies to all projects.

## Help levels

Each language has its own help level, Beginner by default. Change it on the step card or in Settings.

- **Beginner:** the complete code for the step, with every keyword, construct and function call explained when you point at it; **Open file** takes you to the line of the change.
- **Intermediate:** a description, where the change goes, and pseudocode; you write the code. Only what is new or unusual in the language is explained.
- **Expert:** a short description and where the change goes.

Every level explains why. Claude explains each language on its own terms, without comparing it to others.

## Takeover, Keep and Undo

Before Claude takes over, Tandem saves your unsaved files and takes a snapshot of the project. While Claude works, the editor is read-only and ⌘. stops it. Afterwards a card lists every file Claude created, modified or deleted, including files changed by commands it ran. Press **Keep** to accept a change, or **Undo** to put the file back as it was. Undoing everything returns the plan to the step where the takeover started.

## Permissions

The **Permissions** button next to Model and Effort decides how often Claude asks before it acts. The choice is saved for all projects.

- **Ask** (the default): an Allow/Deny card for each command Tandem does not allow by itself. Claude edits files only during a takeover, or when Claude builds.
- **Auto**: Claude Code's auto mode. Its safety check lets routine commands run and asks only about risky ones. Claude still edits files only during a takeover, or when Claude builds.
- **Bypass**: nothing asks. Every command runs, and Claude may edit project files in any turn when you ask it to. The button is shown in the warning colour.

In every mode Claude's edit tools are refused outside the project folder. Keep and Undo exist only for a takeover: a command that runs in another turn, an edit when Claude builds, and in Bypass an edit outside a takeover have no snapshot and cannot be undone in Tandem. The details are in [docs/tandem/companion.md](docs/tandem/companion.md#what-claude-may-do).

## Tests

```sh
~/.cargo/bin/cargo test --workspace
~/.cargo/bin/cargo clippy --workspace --all-targets -- -D warnings
~/.cargo/bin/cargo fmt --check
(cd crates/tandem-claude/helper && npm ci && npm test)
python3 -m unittest discover -s scripts/tests
```

No test starts a real Claude turn: the Rust tests drive a scripted fake helper, and the helper's tests use a mock of the Claude Agent SDK.

## Packaging

Building, verifying, installing and rolling back a local release are described in [docs/tandem/local-use.md](docs/tandem/local-use.md).

## Limits

- UTF-8 text files up to 2 MiB, and at most 32 open tabs.
- One Claude turn at a time in each conversation. A takeover waits while another conversation of the project runs.
- A folder given to `tandem` while Tandem runs is refused, because one Tandem runs at a time.
- The plan is fixed once Build starts; a different plan needs a new task.
- Undo does not cover ignored files (for example anything in `target/` or `node_modules/`), and cannot restore files over 2 MiB.
- Keep and Undo cover takeovers only. Commands Claude runs in other turns, its edits when Claude builds, and its edits outside a takeover in Bypass cannot be undone in Tandem.
- A packaged Tandem is a local ad hoc build for your own Mac: it is not notarized, and it contains Anthropic's proprietary Claude Code binary, so it must not be redistributed.

## More

- [docs/tandem/companion.md](docs/tandem/companion.md): the design in detail: the flow, what Claude may do, subscription and privacy rules, the architecture.
- [docs/tandem/local-use.md](docs/tandem/local-use.md): installing, first run, shortcuts, recovery and building a release.
- [docs/tandem/third-party-notices.md](docs/tandem/third-party-notices.md): what the third-party notices of a release cover.
- Historical documents from the earlier Codex-based design, kept for reference: [the original plan](docs/tandem/README.md), [product](docs/tandem/product.md), [architecture](docs/tandem/architecture.md), [UX](docs/tandem/ux.md), [roadmap](docs/tandem/roadmap.md), [verification](docs/tandem/verification.md), [guided companion verification](docs/tandem/guided-companion.md), [native glass refresh](docs/tandem/native-glass-refresh.md), and the milestone reports [M0](docs/tandem/m0-progress.md), [M1](docs/tandem/m1-progress.md), [M2](docs/tandem/m2-progress.md), [M3](docs/tandem/m3-progress.md), [M4](docs/tandem/m4-progress.md) and [M5](docs/tandem/m5-progress.md).

## License

Tandem's source code is released under the [MIT License](LICENSE). Third-party components keep their own licenses, and a packaged build is still not redistributable because it contains Claude Code (see Limits above).
