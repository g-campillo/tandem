# The Claude chat companion

Tandem is a code editor with one Claude chat beside the code. In that chat you discuss a feature with Claude, agree on one plan, and then build it step by step. You can write each step yourself with Claude's guidance at the help level you choose, or hand the current step, or all the remaining steps, to Claude. Claude runs through Claude Code on your own Claude subscription.

This document describes the design as the code implements it. Setup and day-to-day use are in [local-use.md](local-use.md); the project overview is in the [README](../../README.md).

## The flow

A task moves through four phases: Discuss, Plan, Build and Done. The chat header shows the active task's title on the task button; the task menu shows each task's phase.

```
Chat · Claude
[ Print results as JSON when --json is set ▾ ]  ⚙
[ Chat ]  Step 1 of 3
─────────────────────────────────────────────────
You  Add a --json flag to the CLI
Claude
  ↳ read src/cli.rs
  ↳ searched "clap bool flag"
  Should --json also change error output?
┌ Plan ─────────────────────────────────────────┐
│ Goal: Print results as JSON when --json is set│
│ Done when: output parses as JSON; old output  │
│            unchanged                          │
│ 1. Add `json` to Args      (src/cli.rs)       │
│ 2. Print JSON in run()     (src/main.rs)      │
│ 3. Add a test              (tests/cli.rs)     │
│     [ I’ll write it ]   [ You do it ]         │
└───────────────────────────────────────────────┘
┌───────────────────────────────────────────────┐
│ ▴ Step 1 of 3 · Edit src/cli… [Check my work] │
└───────────────────────────────────────────────┘
┌───────────────────────────────────────────────┐
│ Message Claude…                          [↑]  │
└───────────────────────────────────────────────┘
  Model ▾  Effort ▾  Ask ▾  I build ▾  ◔ Context ◔ 5h ◔ Weekly ◔ Cache
```

The send button sits inside the message box, at its bottom right. The small rings under the box, after the Model, Effort, Permissions and Who builds buttons, show how full the session's context is, the plan's 5-hour and weekly limits (and any model's own weekly limit, such as Fable), and how much of the prompt cache's time is left: the Cache ring is full when Claude has just written the cache, empties as that time runs out, and is empty and grey once the cache is cold. They turn yellow at 50% and red at 80% (the Cache ring when that share of its time has gone), like the Claude Code status line. Click a ring, or Tab to it and press Space, for a card with its figures, reset times and countdowns; Escape or a click outside closes it. The Context ring's card shows the whole window: its title row gives the tokens used of the window, then one bar has a segment in its own colour for each part in use, the free rest as the empty track and the autocompact buffer at the right end behind a dashed line where Claude Code compacts on its own. A row for each part (system prompt, system tools, MCP tools, MCP instructions, custom agents, memory files, skills, messages, free space and the autocompact buffer, or the compact buffer when auto-compact is off) gives its tokens, its share of the window and a small bar in the same colour; a part with no tokens has no row. These colours are the only ones in the chat panel that do not mean a status. Until Claude Code has counted the parts, the card shows the figures and one bar. The rings are redrawn every second while they show. A ring without data is hidden, and so is a limit once its reset time has passed. Tandem asks Claude Code for the plan's usage when the chat connects, every 60 seconds after that and each time the Tandem window becomes active, so use of the same plan elsewhere, such as in the `claude` CLI, shows within a minute.

Commands Claude ran, its edits and the files it wrote show in code cards, and code in its replies in boxes that look the same, with the language and a **Copy** button in the top-right corner. A card or box shows at most 16 lines and scrolls inside itself past that, and sideways for long lines, with a scroll bar along each edge that has more; once it reaches its end, the wheel scrolls the chat again. Every **Copy** button in the chat, and the sign-in command's in Settings, shows a check mark and `Copied` for about a second after a click.

Each tool call's line starts with a small icon of its tool, in the colour of the line's text: a terminal for Bash and PowerShell, a page for Read, a page with a plus for Write, a page with a pen for Edit, a magnifier for Grep and Glob, a globe for web searches and fetches, a checklist for the todo list and Claude Code's tasks, a robot for a subagent (Agent), a book for a skill, and the Model Context Protocol logo for MCP tools (`mcp__<server>__<tool>`) and MCP resources. Any other tool gets a wrench, and a call saved before calls had details gets the icon of its kind. The calls a subagent made, under its Agent line, have their icons too. While Claude runs a tool, the working line shows that tool's icon before `Running <tool>…`. Each finished call shows its outcome by shape as well as colour: a check when it returned, a cross when it failed, a square when its turn ended first.

When Claude makes the same tool call several times in a row (the same tool, the same input and the same result, with nothing between them in the chat), the chat shows it once, with `× <count>` after its line, such as `× 50,000`; its command, edit or output shows once. The calls under a subagent's line merge the same way. A call that has not returned yet, a subagent's own Agent call and a call saved before calls had details never merge.

While the transcript is scrolled to its very bottom, it stays there as anything new arrives or grows: your message, Claude's reply as it streams, tool calls and their output, the working line, a card, or a taller message box. Scroll up, even a little, and it stays where you left it while Claude goes on; scroll back to the bottom and it follows again. Sending a message, and opening or switching a task, goes to the latest message. The chat and a subagent's view lay out only the part of their transcript on screen, so a conversation with tens of thousands of tool calls opens and scrolls like a short one.

While a turn runs, the last line of the chat shows Claude's spark turning, what Claude is doing (thinking, writing, running a tool) and for how long. In the Agents view a spinner beside a conversation shows that Claude works there. A turn Claude Code starts by itself, such as after a background task ends, shows the same line and the composer's stop button.

Claude Code can run work beside the conversation: subagents (its Agent tool), shells started in the background, workflows, and MCP or monitor tasks. While any of it runs, also after the turn has ended, a panel above the message box lists it. A workflow, including one that Claude starts from a script in Code Mode, stays in the panel until it finishes, fails or is stopped. It shows its name, a bar of its finished agents (done, skipped or failed) out of the agents it has started or queued so far, how many failed and how many wait in Claude Code's queue: a workflow script adds agents as it goes, so there is no total up front and the bar can move back. A workflow with two phases or more shows each phase's finished agents out of its agents on the line under it. Under that are up to four of its running agents, with each one's agent type, the tool it called last and for how long. Each subagent shows its type, the tool it called last (or Claude Code's own status line) and for how long. `N shells` opens the list of background shells, and a click on one shows the end of its output, read once a second. Every line but a workflow's agents has a stop button. Work that Claude Code started counts as Claude working: the conversation's helper stays open, the sidebar shows the spinner, and Quit and window close ask first. When a job ends, Tandem reloads the project's files, as it does after a turn.

**View** on a subagent's call, or on its line in the panel, opens a read-only view of that subagent in place of the chat: what Claude asked it, its text and thinking, and its tool calls with the same cards, live. The same call made several times in a row shows once with `× <count>`, as in the chat. It has no message box. Only the main Claude talks to its subagents. **Back** returns, one level at a time for a subagent opened from inside another. Agents that a workflow runs have no view: Claude Code gives them no task of their own and does not forward their messages.

Each project has its own list of tasks. The task button in the chat header shows the active task's title (`Tasks` when there is none) with a border and a `▾`; its menu offers `New conversation` (also in the **Chat** menu) and lists the tasks as `<title> · <phase>`. A title too wide for the button ends in `…`, and in the menu a title longer than 40 characters is cut to 40 with `…`, so the phase always shows. A new task is titled after your first message: at once with its first line (up to 60 characters), and a few seconds later with a name of three to six words that Claude Haiku writes from the message. The name stays when Claude proposes a plan. If Haiku fails or does not answer within 30 seconds, the first line stays. Tasks that already have a name keep it. `New conversation` shows an empty conversation that is not in use, or starts a new one. You can switch conversations while Claude works: the conversation you leave goes on, and the menu adds `· working` to it, or `· waiting for you` while a permission card or Claude's questions wait.

### Discuss

Describe what you want in the composer (Enter sends, Shift+Enter adds a line). The message box is one line tall while empty and grows with your text up to eight lines; a longer message scrolls inside the box. Claude researches before it answers: it reads the project's code, searches the web when facts may have changed, and asks clarifying questions in the chat. What it does shows in the transcript as short activity lines such as `↳ read src/cli.rs`, `↳ searched "clap bool flag"` or ``↳ ran `cargo test` ``. Claude does not change files in this phase, unless Permissions is set to Bypass and you ask it to.

A message that starts with `/` goes to Claude Code exactly as typed, so Claude Code's slash commands and your skills keep working. Type `/` to choose one from a list (see [The message box](#the-message-box)).

### Plan

When you and Claude agree on what to build, Claude puts a plan card in the chat: the goal, the "done when" criteria, and small numbered steps. Each step does one thing: create one file, make one focused edit to one file, or run one terminal command (a command is always its own step). Tandem checks the plan before showing it, for example that every file step names a path inside the project, and sends Claude the problem to fix when it does not.

To change the plan, say so in the chat; Claude sends the whole revised plan and the new card replaces the old one. The latest plan card has two buttons while Claude is idle and connected:

- **I’ll write it** starts a guided build: you write the code, Claude guides each step.
- **You do it** hands the whole plan to Claude (a takeover of all the steps, described below).

Once Build has started the plan is fixed. If Claude needs a different plan, it says so, and you start a new task.

### Build, guided

While a step is open, two tabs sit under the chat header: **Chat** and **`Step <n> of <total>`**. The Step tab shows the step card, which fills the chat between the tabs and the message box. Its title, `Step <n> of <total> · <Create|Edit|Run> <target>` with a `Help: <level> ▾` button, stays at the top and its buttons at the bottom. The guidance between them scrolls when it is longer than the chat, and keeps its place when you switch tabs. The Chat tab shows the transcript, with a one-line bar above the message box: the step's title, cut with `…` when the chat is narrow, and **Check my work**. Clicking the title opens the Step tab. Claude prepares the guidance for the step (`Preparing this step…`); the card then shows:

- a one-line summary and `Why:`, the reason for the change;
- `Where:`, the place of the change: at the beginner level the line it goes next to (for example ``Insert after `pub name: String,` ``), at the other levels a description in words (for example ``in `src/cli.rs`, inside `struct Args`, after the `name` field``);
- the code (with **Copy**) at the beginner level, or pseudocode at the intermediate level;
- for a command step, the exact command with **Copy** and **Open terminal** (opens the terminal at the bottom of the window);
- explanations of the parts of the code or command: point at a part and a card shows what it does, and every place the part occurs is highlighted. **Explain the parts** under the block lists every part with its explanation. Above the beginner level the explained parts are underlined. An explanation whose part is not in the code (possible with pseudocode, and in guidance saved by earlier versions) is listed under `More explanations`.

```
[ Print results as JSON when --json is set ▾ ]  ⚙
  Chat  [ Step 1 of 3 ]
─────────────────────────────────────────────────
┌ Step 1 of 3 · Edit src/cli.rs Help: Beginner ▾┐
│ Add a `json` flag field to the Args struct.   │
│ Why: clap turns each field into a flag.       │
│   #[arg(long)]                                │
│   json: bool,                         [Copy]  │
│                                               │
│ [Open file] [Check my work] [Do it for me]    │
│ [Build the rest for me]                       │
└───────────────────────────────────────────────┘
┌───────────────────────────────────────────────┐
│ Message Claude…                          [↑]  │
└───────────────────────────────────────────────┘
```

Code on the step card, and fenced code in Claude's replies and check cards, has the editor's syntax colours in light and dark mode, for Rust, Go, TypeScript, JavaScript and JSX, Python, Java, shell, JSON, TOML, Markdown and diffs. Pseudocode and other languages are shown plain.

The card's buttons:

- **Open file** (file steps) opens the step's file, as a new buffer if it does not exist yet. At the beginner level it takes you to the change: the cursor goes to the end of the line the new code follows (or the start of the line it precedes), and the lines to replace or remove are selected. Claude names the line and its text, and Tandem checks both against the file as it is in the editor, unsaved changes included, before it shows the guidance. If the file changed since then, Tandem looks for the line's text again; if it is gone, the file opens at the top. At the intermediate and expert levels the file opens without moving the cursor, because `Where:` says where to look.
- **Check my work** (⌥⌘C) asks Claude to inspect your work on this step. Claude may run build, test and lint commands for this. Files with unsaved changes are named in the request, and Claude is told to read them from the editor; commands only see saved files. The verdict appears as a card: `Step <n> looks right`, or `Step <n> needs changes` with each finding as `<path>:<line>  <problem>`, its reason and a hint. A finding with a path opens the file at that line. A pass moves the plan to the next step, and Claude prepares its guidance without being asked.
- **Do it for me** and **Build the rest for me** hand the work to Claude (see takeover below).
- **Guide me through this step** appears when the card has no guidance (for example after a Stop) and asks Claude again.

The chat switches tabs by itself. When Claude has prepared the guidance for a step whose guidance the chat has not shown yet, the Step tab opens; so after a passed check the verdict stays in view until the next step is ready. While a takeover's changed files wait for **Keep** or **Undo**, a new step's guidance does not open the Step tab, so the changes card stays in view; the bar opens the step when you are ready. When Claude starts answering in the transcript, the Chat tab opens at the latest message. That happens after you send a message; after **Check my work** (on the card, on the bar or with ⌥⌘C), **Do it for me**, **Build the rest for me**, **Check again**, **Fix it for me**, **Commit** and **Commit & push**; when Claude checks the whole task by itself after the last step; and when Claude asks for a permission. **Guide me through this step** and a new help level keep the tab you are on, and their guidance shows on the Step tab. Guidance that was already stored, such as when you open a task, does not switch the tab. Opening or switching a task shows its Chat tab. The tab is not saved: a project opens on the Chat tab.

You can keep chatting during the build. Claude answers your questions about the active step but does not edit files; in Bypass it may, when you ask for a change.

After the last step, Claude checks the whole task against the "done when" criteria, again without being asked. A pass shows `The plan’s “done when” criteria are met` and the task is done. Otherwise the card says `Not done yet` with what is missing. The second tab is then **Final check**, with a card `All steps are finished` that offers **Check again** and **Fix it for me**, and the bar on the Chat tab offers **Check again**.

### Build, takeover

A takeover lets Claude do the work itself, by editing files and running commands in the project. There are two scopes:

- **Do it for me** (step card): only the active step. Claude does it, records it as done, and stops; the plan moves to the next step and Claude prepares its guidance, so you continue writing.
- **Build the rest for me** (step card), **You do it** (plan card) and **Fix it for me** (final card): every remaining step, in order. When the steps are done, Claude checks the "done when" criteria, fixes what fails, and reports the result. If Claude needs a decision from you, it stops and asks in the chat; your answer lets it continue the same takeover.

A note appears in the transcript as Claude finishes each step (`Step <n> done: …`). Before Claude starts, Tandem saves your unsaved buffers, because Claude edits the files on disk. It closes new tabs that were never saved and are still empty, so no empty files are created. It does not start when a save is still running, when an unsaved buffer's file changed on disk, or when an unsaved buffer is read-only. A note in the chat lists the files Tandem saved. While Claude works, the editor is read-only, saving is paused, and the title bar shows `Claude is editing files · ⌘. stops`.

When the takeover turn ends, a card `Claude changed <n> files` (`1 file` for one) lists every file that differs from before, each marked `Created`, `Modified` or `Deleted`:

- **Keep** accepts Claude's version of that file. **Undo** restores the file as it was before the takeover: a modified file gets its old content and permissions back, a deleted file returns, a created file is removed. **Keep all** and **Undo all** act on every file you have not decided yet.
- Keep and Undo work even when Claude is not connected, but not while Claude is working.
- Undo refuses, and leaves the file alone, when the file changed again after Claude's edit or has unsaved changes in the editor. Save or close it first.
- When you undo every file of a takeover and keep none, the plan goes back to the step where the takeover started, and Claude, when connected, prepares that step's guidance again.
- Starting another takeover keeps every earlier change you had not decided on, and the chat says so (`Earlier changes from Claude were kept.`).

Stop (⌘.) during a takeover ends it at once. The files Claude changed so far are listed for Keep or Undo, the task returns to the guided build, and nothing else starts by itself.

#### What Undo can restore

Before the takeover starts, Tandem takes a snapshot of the project's files; when it ends, it compares the project with the snapshot. Because Tandem compares the files themselves, changes made by shell commands are listed too. The snapshot covers the project's files that are not ignored:

- Files that are ignored (by `.gitignore` or a similar ignore file) and the folders `.git`, `target`, `node_modules`, `.tandem-local`, `.venv` and `__pycache__` are not tracked, so Undo cannot restore them. The changes card says so in its last line.
- Files up to 2 MiB are stored and can be restored. Larger files are tracked, so a change to one is listed, but its **Undo** is disabled (`Too large to restore`). Files over 64 MiB are not tracked at all. Each snapshot stores at most 256 MiB; files beyond that are tracked but cannot be restored.
- A project with more than 20,000 files that are not ignored cannot be taken over, because the snapshot would be incomplete.

Snapshots live in the Tandem state folder under `takeover/<id>/` and are removed once every file of that takeover is decided. They survive a restart: if Tandem closes during a takeover, the next start lists what Claude changed for review and notes `Tandem closed during a takeover. Review what Claude changed.`

### Done

A finished task shows `Task complete.`, and the task menu lists it as `<title> · Done`. The second tab becomes **Task complete**: its card shows the goal and what the task took (`4 steps · 6 files changed`: the files of the plan's file steps and those Claude changed in a takeover and you kept; files changed only by a command step are not counted). On the Chat tab the bar reads `Task complete · 4 steps · 6 files changed`, opens that tab, and has no button.

- **Commit** and **Commit & push** appear when the project is in a git repository (the one whose branch the status bar shows). Each sends a chat turn (`Commit the changes`, `Commit and push the changes`) in which Claude runs `git status` and `git diff`, commits only this task's files (it stages them by name, never with `git add -A`, `git add .` or `git commit -a`, leaves out unrelated changes and anything that may hold secrets, and asks when unsure), writes the message following the repository's conventions and the commit rules in `CLAUDE.md`, and, for Commit & push, pushes the current branch, setting its upstream when it has none. Files with unsaved changes in the editor are named to Claude, because git does not see them. Claude is told not to edit files, amend, rebase or force-push in this turn; in Ask and Auto its edit tools also stay closed, in Bypass they do not. Your **Permissions** setting decides whether each git command asks first: Ask shows **Allow** and **Deny** for `git add`, `git commit` and `git push`, Auto leaves it to Claude Code, Bypass never asks. Tandem does not check which files Claude stages: keeping unrelated or secret files out of the commit relies on Claude following these instructions and on your Permissions mode, so use Ask when you want to see each `git add` first. Both need Claude connected and idle, and a task with a plan (without one, the banner says `Can’t commit: this conversation has no plan.`).
- **Close conversation** marks the conversation closed: the card and the tabs go away, the chat notes `Conversation closed.`, and the task menu lists it as `<title> · Closed`. The task stays selected and you can keep chatting; nothing is archived and no new task starts. It works without Claude, but not while Claude is working.

You can still chat with Claude about a finished task; Claude no longer edits files in it, except in Bypass when you ask for a change. Start a new task for the next feature.

## Who builds

The **Who builds** button under the message box, after Permissions, says who writes the code in the conversation: **I build** or **Claude builds**. Each conversation keeps its own choice. A new conversation starts with the last choice; before the first choice it is **I build**.

- **I build** is the flow above: Claude guides, and you write the code or hand steps to Claude in a takeover.
- **Claude builds** works as Claude Code does: each message starts an agent turn, in which Claude does the work. It edits the files inside the project directly and runs the commands the work needs, as your Permissions setting says (see [What Claude may do](#what-claude-may-do)). There is no plan card, no step card, no snapshot and no Keep or Undo; use git to undo its changes.

A change applies from the next message; a turn that runs keeps its kind. Claude Code can also work outside your turns: subagents and workflows that go on in the background after Claude's reply has ended, and a turn Claude Code starts by itself when such work ends. That work follows the conversation's current choice and your Permissions mode, also when you change them while it runs. Under **Claude builds** it may edit the files inside the project as in an agent turn. Under **I build** its edits, also through MCP tools, are refused in every Permissions mode, and Claude is told that you write the code in this conversation. Its commands follow Permissions as in a turn: in Ask the same commands ask you, and in Bypass they run without a card. While one of your turns runs, every tool call, the background work's included, follows that turn's rules. Switching to **Claude builds** keeps the task's plan, its steps and their guidance stored, but hides them: the plan card has no buttons, and the second tab and the build cards go away. Switching back to **I build** shows them again. While Claude builds, **I’ll write it**, **Guide me through this step**, **Check my work** (⌥⌘C), **Do it for me**, **Build the rest for me** and **You do it** are refused, and the chat shows `Claude builds in this conversation. Choose I build under Who builds to use the plan and its steps.`

## Help levels

Every guided step uses one of three help levels. The level is saved per language, and the step card's `Help: <level> ▾` button or Settings (⌘,) → **Claude** → **Help level** changes it. The default is Beginner.

| Level | File step | Command step |
| --- | --- | --- |
| Beginner | The complete code, an explanation of every keyword, construct and function call in it, and the exact line of the change | The exact command, and an explanation of every token |
| Intermediate | A description, where the change goes in words, and pseudocode, not the finished code; the explanations cover only what is new or unusual in that language | The exact command; the explanations cover only the unusual parts |
| Expert | A short description, where the change goes in words, and the reason | The exact command, a short description and the reason |

At every level Claude must say why: guidance without a reason is refused and sent back to Claude. Tandem checks each level's shape too (for example, Intermediate guidance that contains finished code is refused, and so is a Beginner explanation of a part that is not in the code, or a Beginner location whose line does not match the file), so Claude cannot quietly give more or less help than you asked for. Claude explains each language on its own terms and does not compare it to other languages unless you ask.

A step's language comes from its file's extension (`.rs` Rust, `.go` Go, `.ts`/`.tsx` TypeScript, `.js`/`.jsx`/`.mjs` JavaScript, `.py` Python, `.java` Java, `.swift` Swift, `.vue` Vue, `.svelte` Svelte, `.html` HTML, `.css`/`.scss`/`.less` CSS, `.sh` Shell), or from the language Claude names for a command step. Settings lists those twelve languages plus any other language that has a saved level. Guidance is stored per step and level: switching to a level you already had shows the stored guidance at once, and a new level asks Claude for new guidance.

## What Claude may do

Two things decide what Claude may do in a turn: the turn's **policy** and the **Permissions** mode you chose.

Tandem runs every Claude turn under one of five policies. Discussing and planning use **discuss**; questions and guidance during the build use **guided**; **Check my work** and the final check use **check**; a takeover uses **takeover**; every turn of a conversation where Claude builds uses **agent**. In an agent turn, `propose_plan`, `show_step`, `report_check` and `step_done` are refused.

### Permissions

The **Permissions** button next to Model and Effort, and the **Permissions** choices in Settings (⌘,) → **Claude**, choose how often Claude asks before it acts:

- **Ask** (the default). Tandem asks you, with an Allow/Deny card, before a command it does not allow by itself.
- **Auto.** Claude Code's auto mode: its safety check lets routine actions run and asks only about risky ones, with the same card. Tandem's own rules add no cards.
- **Bypass.** No card ever appears: every command runs, and Claude may edit files inside the project in any turn, not only during a takeover. The button is shown in the warning colour while Bypass is on.

The choice is saved for all projects and applies from the next message. It applies at once to the work Claude Code runs outside your turns (see Who builds above); there Bypass runs every command without a card but lets Claude edit only where Claude builds. A switch to Bypass made in another conversation reaches that work once this conversation's session reopens, before its next message. Switching between Ask and Auto restarts nothing. Switching to or from Bypass reopens the task's Claude session (the conversation is kept), because Claude Code accepts its `bypassPermissions` mode only in a session started for it; this is not offered while Claude is working. If Claude Code refuses a mode, because auto mode is not available for your plan or the selected model or because your settings switch a mode off, Tandem switches back to Ask and says so in the chat.

In the tables, **Runs** means without a card, **Asks you** means an Allow/Deny card, and **Refused** means Claude is told no.

**Ask**

| | discuss, guided | check | takeover | agent |
| --- | --- | --- | --- | --- |
| Read code, search the project and the web | Runs | Runs | Runs | Runs |
| Read-only shell commands | Runs | Runs | Runs | Runs |
| Build, test and lint commands | Asks you | Runs | Runs | Runs |
| Other shell commands | Asks you | Asks you | Claude Code's rules decide | Claude Code's rules decide |
| Edit files inside the project | Refused | Refused | Runs | Runs |
| Edit files outside the project | Refused | Refused | Refused | Refused |
| Edit files through MCP tools (see below) | Refused | Refused | Claude Code's rules decide | Claude Code's rules decide |
| Other tools (for example the rest of your MCP servers' tools) | Claude Code's rules decide | Claude Code's rules decide | Claude Code's rules decide | Claude Code's rules decide |

**Auto**

| | discuss, guided | check | takeover | agent |
| --- | --- | --- | --- | --- |
| Read code, search the project and the web | Runs | Runs | Runs | Runs |
| Read-only shell commands | Runs | Runs | Runs | Runs |
| Build, test and lint commands | Runs | Runs | Runs | Runs |
| Other shell commands | Auto mode decides | Auto mode decides | Auto mode decides | Auto mode decides |
| Edit files inside the project | Refused | Refused | Runs | Runs |
| Edit files outside the project | Refused | Refused | Refused | Refused |
| Edit files through MCP tools (see below) | Refused | Refused | Auto mode decides | Auto mode decides |
| Other tools (for example the rest of your MCP servers' tools) | Auto mode decides | Auto mode decides | Auto mode decides | Auto mode decides |

**Bypass**

| | discuss, guided, check, takeover, agent |
| --- | --- |
| Read code, search the project and the web | Runs |
| Read-only shell commands | Runs |
| Build, test and lint commands | Runs |
| Other shell commands | Runs |
| Edit files inside the project | Runs |
| Edit files outside the project | Refused |
| Edit files through MCP tools (see below) | Runs |
| Other tools (for example the rest of your MCP servers' tools) | Runs |

- **Reading and research are always allowed.** Read-only shell commands are commands such as `ls`, `cat`, `head`, `grep`, `rg`, `find` (without actions such as `-delete` or `-exec`), `git status`, `git diff`, `git log`, `git show`, and `cd` into a subfolder, also chained with `&&` or piped into `head`, `tail`, `grep`, `rg`, `wc`, `sort` or `uniq`. Tandem's rule does not check the paths these commands read, so they can also read files outside the project.
- **Build, test and lint commands** run without asking during Check my work, a takeover and an agent turn, and in every turn in Auto and Bypass. They include `cargo build`, `cargo check`, `cargo test`, `cargo clippy` and `cargo fmt --check`; `go build`, `go test` and `go vet`; `npm test` and `npm run test|lint|build|typecheck|check`; `tsc --noEmit`; `pytest` and `python -m pytest|unittest`; `ruff check`; `mypy`; `mvn test`; `gradle test`; `swift build` and `swift test`; and `make test|check|lint|build`. A command that would rewrite files (`--fix`, `--write`, `-w`, `cargo fmt` without `--check`) or uses redirection (other than `2>&1`), `;`, `$(…)` or backticks is never treated as read-only or as a build command. The exact rules are in `crates/tandem-claude/helper/src/policy.mjs`.
- **In Ask and Auto, edits happen only during a takeover and in an agent turn.** In other turns, Claude Code's `Edit`, `Write` and `NotebookEdit` tools, and MCP tools that edit files, are refused with a message that says why, so Claude explains the change instead: `Who builds is Me in this conversation: the user writes the code, so Tandem does not let Claude change files. Explain the change instead.` in discuss and guided turns, and `This turn checks the user's work, so Tandem does not let Claude change files. Report what needs to change instead.` during a check. Edits inside the project during a takeover are accepted without a card, and the changes card lets you undo them. Edits inside the project in an agent turn are accepted without a card too, but no changes card follows.
- **MCP tools that edit files.** Tandem counts a tool of one of your MCP servers as an edit when its name contains one of the words edit, write, create, delete, remove, rename, move, copy, replace, patch, apply, insert, update, refactor, modify, append, overwrite, mkdir, rmdir or unlink (in `snake_case`, `kebab-case` or `camelCase`) and its input names a file or folder: a non-empty value under a key such as `path`, `file_path`, `relative_path`, `file`, `files`, `filename`, `dir`, `directory`, `folder`, `source` or `destination`, also nested. So `write_file` or `edit_block` with a path counts, while `read_file`, `list_directory` or a tool that creates a GitHub issue does not. Such a tool follows the edit rows of the tables. Tandem's own tools and every other MCP tool follow Claude Code's rules as before. The exact rule is `isMcpEdit` in `crates/tandem-claude/helper/src/policy.mjs`.
- **In Bypass, Claude may edit project files in any turn.** Tandem tells Claude to do so only when you ask for a change in the chat; guidance and checks still explain instead of writing your code. The editor stays editable: an open file without unsaved changes reloads when Claude changes it, and a buffer with unsaved changes is kept and marked `Disk changed`.
- **Edits outside the project folder are refused in every mode**, also when the path gets there through a symlink. This rule covers Claude Code's edit tools; a shell command is not checked this way.
- **Other shell commands ask you in Ask** with an Allow/Deny card that shows what Claude wants to do and the exact command. Stop also denies a pending card. There is no "always allow" button. In Auto, Claude Code's auto mode decides, and what it asks about shows the same card. In Bypass they run.
- **Claude Code's own rules decide the rest in Ask:** shell commands during a takeover or an agent turn that are neither read-only nor build commands, and tools Tandem has no rule for, such as those of your MCP servers. These rules include the allow and deny rules in your Claude Code settings when **Use my Claude Code setup** is on. Whatever they would ask you about shows the same Allow/Deny card. In Auto, auto mode decides these. In Bypass they run, and Tandem also allows what Claude Code would still ask about in its own bypass mode, such as an ask rule in your settings or its check for a dangerous `rm`. Deny rules in your Claude Code settings apply in every mode.
- **Keep and Undo cover takeovers only.** Tandem takes a snapshot only before a takeover. A command that Claude runs in any other turn, after you allow it in Ask or without a card in Auto and Bypass, can change or delete files, and so can an edit in an agent turn, or in Bypass an edit outside a takeover. None of these has a snapshot, so Tandem cannot undo them; use version control for that.

Claude Code's plan mode and worktree tools are switched off in every mode, because Tandem's chat and plan card replace them. Claude's questions (Claude Code's `AskUserQuestion`) reach you in every mode, Bypass included; see [Claude's questions](#claudes-questions). Tandem uses Claude Code's `bypassPermissions` mode only while Permissions is set to Bypass.

Claude always works in Claude Code's Code Mode, which has no setting: instead of one tool call at a time, Claude can write a short script that makes many tool calls. The rules above still apply to each call in a script on its own: every command and edit is checked, shows as its own line in the transcript and, where the tables say **Asks you**, gets its own Allow/Deny card. When Claude Code cannot use Code Mode, for example with an older model, Claude calls its tools one at a time and nothing else changes.

## Claude's questions

When Claude asks you something with Claude Code's `AskUserQuestion` tool, a dialog opens over the window, in every Permissions mode. It shows Claude's questions one at a time. With several, a chip for each question at the top shows its header, with a check once it has an answer, and takes you to it. The options are cards: `Choose one.` or `Choose one or more.` says how many you may pick. Once you click in the dialog or press Tab, the keys 1 to 4 choose an option and Enter moves to the next question, and on the last one submits. Until then the hint under the question says to press Tab. Escape dismisses the dialog at any time. **Your own answer** under the options takes text of your own, up to 4,000 characters, which Claude reads after the options you chose. **Submit** sends the answers once every question has one. **Dismiss** answers `[No preference]` to every question, and Claude goes on without your answer.

When an option has a preview, a column on the right shows it: the option under the pointer, else the first one you chose. Claude writes previews as HTML. On macOS they show in a WebKit view that runs no JavaScript, loads nothing from outside (its Content-Security-Policy allows only inline styles and `data:` images, and Tandem turns off the preview's `<link>` tags), keeps no cookies or other data, and ignores clicks, so it opens no link. Elsewhere the column shows the HTML as text.

The conversation waits for you meanwhile. The Agents view shows its dot in the warning colour, and the task menu `waiting for you`. Stop dismisses the questions. When Claude Code withdraws them, as when the turn is interrupted, the dialog closes. Showing another conversation closes the dialog and forgets your choices; the questions wait, and the dialog opens again when their conversation shows.

## Subscription and privacy

Tandem uses your Claude subscription through Claude Code, and nothing else:

- **No token handling.** Claude Code signs itself in (`claude auth login`) and keeps its own credentials. Tandem never reads, stores, logs or forwards OAuth tokens, anything from Claude Code's credentials in `~/.claude`, or the Keychain. It only looks at the account summary Claude Code reports: provider, subscription type and where an API key would come from.
- **Scrubbed environment.** Tandem starts the helper, and the helper starts Claude Code, without `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN` or any variable that starts with `CLAUDE_CODE_USE_`, so a turn cannot fall back to API billing or another provider.
- **First-party subscription only.** A session opens only when Claude Code reports the first-party Anthropic provider, a subscription type, and no API key. Claude Code's start-up message is checked too: if it names an API key, the turn stops and the session is refused. Otherwise the chat shows `Claude subscription required` with the reason; there is no API-key field and no fallback. When Claude Code is signed out, the chat shows `Sign in to Claude` with the command to run and a **Reconnect** button.
- **Task names.** The short name Claude Haiku gives a new task comes from a separate one-turn Claude Code request on the same subscription, with no tools, no settings files, hooks, MCP servers or `CLAUDE.md`, and no saved transcript, so it never shows in `claude --resume`. It passes the same account checks as a session (the account before the message goes out, Claude Code's start-up message after), and gives no name when they fail. It counts toward your plan's usage like any other request. Tandem sends it only the task's first message, up to 2,000 characters.

What Claude reads while it works (project files, unsaved buffers it asks for, command output, web pages) becomes part of the conversation, as in any Claude Code session. Tandem's own copy of the chat stays in its local database.

### Use my Claude Code setup

Settings (⌘,) → **Claude** has a switch, **Use my Claude Code setup**, on by default:

- **On:** Claude Code loads your user settings (`~/.claude/settings.json`), the project's `.claude/settings.json` and `.claude/settings.local.json`, `CLAUDE.md` files, MCP servers, skills and plugins, as running `claude` in the project folder would.
- **Off:** Claude Code loads no settings files and no `CLAUDE.md`, and uses no MCP server but Tandem's own tools.

It applies to every project, so turn it off before you open a project you don’t trust. A project's `.claude` folder and `.mcp.json` can add hooks that run shell commands, MCP servers, and permission rules that let commands run without a card, and its `CLAUDE.md` steers what Claude does. Changing the switch reopens the task's Claude session; it is disabled while Claude is working.

## Model and effort

The composer has a **Model** button and, when the selected model supports effort levels, an **Effort** button. The model list is the one Claude Code reports for your account when the session opens. `Default` means Claude Code's default model, and `Effort: Default` means no effort override. Choices are saved for all projects and apply from the next message; nothing restarts. Choosing a model that does not support the saved effort clears the effort. If a saved model is no longer offered, Tandem switches back to Default and says so. The **Permissions** button beside them is described under [What Claude may do](#what-claude-may-do).

The pickers and the usage rings stay on one line under the message box. When the line is too narrow for all of them, Permissions shows only its value (`Ask`), and Who builds always does (`I build`), then the rings lose their names, then every picker but Model shows only its icon, and last Model too. Each picker's accessible name still gives its name and its value, such as `Model: Default` or `Permissions: Ask` (`picker_texts` in `crates/tandem/src/workspace/chat_layout.rs`); a picker shown as an icon alone has a tooltip (Model and Effort name their choice; Permissions and Who builds keep their explanations); and a ring without its name still opens its card on a click or Space. In the Agents view no line divides the transcript from the composer; the Code view's chat pane keeps it.

## The message box

The message box has a **+** button at its left and Send at its bottom right, with Stop beside Send while Claude works. Its placeholder reads `Message Claude, / for commands, @ for files`.

**Drafts.** Each conversation keeps its own unsent message. Its text and attachments stay with it while another conversation shows, and come back when it shows again. Drafts are kept in memory only, so they are gone when Tandem quits.

**The / list.** A `/` at the very start of a message opens a list of Claude Code's slash commands over the box, each with its argument hint and description. What follows the slash filters the list by name or alias, best match first. Picking a command writes `/<name> ` into the message and does not send it. The commands are the ones Claude Code reports for the session: the helper takes them from the SDK's initialization result when the session opens, and Tandem replaces its list each time Claude Code sends `commands_changed`. There is no other source, so until the session opens the list shows `Commands load when Claude connects.` Your user and project commands and your skills are in the list only with **Use my Claude Code setup** on; with it off, Claude Code loads none of them. A message that starts with `/` goes to Claude Code exactly as typed, picked from the list or not.

**The @ list.** An `@` at the start of a word opens a list of files to attach:

- A bare word, such as `@cli`, searches the project's files and ranks them as Quick Open does. The project's file index is read in the background (`Listing the project’s files…`) and used again for 30 seconds.
- A path that starts with `/` or `~`, such as `@~/Desktop/` or `@/tmp/`, lists that folder, read in the background: the entries whose name starts with what follows the last `/` (case ignored), folders first, then by name, at most 200. Hidden entries show only when that part starts with `.`. Picking a folder writes it into the message with a `/` after it and keeps the list open on its contents, so a path is built one folder at a time. Such a path may hold spaces.
- Picking a file attaches it and takes its `@…` word out of the message.

Up and Down move through the list, Enter or Tab picks the selected row, and Escape closes the list. A click picks a row and leaves the focus in the message. A list that shows only a note, such as `No project file matches cli.`, does not take Enter, so Enter still sends.

**Attachments.** Files attach in three ways: from the @ list, with the **+** button, which opens the system's file picker, and by a drop on the message box. Each file shows as a chip above the message with its name, its whole path in a tooltip, and × to take it off. A file already attached is not added again. A message may be files alone. In the transcript the chips show under **You**, below the message's text, or alone for a message of files alone. The transcript keeps each file's path and kind, not its content, and messages saved before attachments load as before. After a lost session, the recap names the files attached to the messages it lists.

Tandem checks a file when it is attached and again when the message is sent, since the file may have changed. The helper checks the same limits when it reads the files. `crates/tandem-core/src/attachment.rs` and `crates/tandem-claude/helper/src/attachments.mjs` hold them; change both together.

| What | Limit |
| --- | --- |
| Files per message | 10 |
| Text file | 256 KB (262,144 bytes), valid UTF-8 with no NUL byte |
| Image: PNG, JPEG, GIF or WebP, told by its first bytes | 3,750,000 bytes |
| PDF (starts with `%PDF-`) | 10 MB (10,485,760 bytes) |
| All the files of one message | 16 MB (16,777,216 bytes), checked by the helper only |

A file that cannot be attached shows `Couldn’t attach <file name>: <reason>.` The reasons are `it cannot be read`, `it is a folder`, `it is not a regular file`, `its path is not absolute`, `its path is not valid UTF-8`, `it is larger than 256 KB, the limit for a text file`, `it is larger than 3.75 MB, the limit for an image`, `it is larger than 10 MB, the limit for a PDF` and `Claude reads only text files, PNG, JPEG, GIF and WebP images, and PDFs`. Past the limits of one message the errors are `Attach at most 10 files to one message.` and `These files add up to more than 16 MB, the limit for one message.`

**How Claude gets the files.** Tandem sends only the absolute paths, in the `turn` or `steer` frame, so a large file does not count against the 8 MiB frame limit. The helper reads each file and gives Claude one user message whose content blocks are the files, in order, then the text:

- a text file: one text block, `<file path="…">`, the file's text and `</file>`;
- an image: a text block `Attached image: <path>`, then a base64 `image` block;
- a PDF: a text block `Attached PDF: <path>`, then a base64 `document` block;
- the text last, as a block of its own: your message with what Tandem adds to a turn, or your message alone for a steer. Text that is empty or only white space adds no block, because Claude's API refuses an empty text block.

The text comes after the files, so a message that starts with `/` still runs as a slash command. The helper reads the files itself, so a file outside the project needs no permission card, and Claude Code's own `@` mentions play no part. Attaching a file lets Claude read it, nothing more: Claude's edits outside the project are still refused, as [What Claude may do](#what-claude-may-do) says.

## Messages while Claude works

While Claude works, Send stays enabled with Stop beside it, and Enter sends too. Settings (⌘,) → **Claude** → **While Claude works** chooses what such a message does, for all projects:

- **Steer** (the default): Claude gets the message in the running turn and reads it at its next step, for example after its current tool call. The message shows in the transcript at once. Send's tooltip reads `Send to Claude now: it reads this at its next step`.
- **Queue**: the message waits above the message box and goes as the next turn once Claude finishes. Send's tooltip reads `Queue: sends when Claude finishes`.

The Send button says what it will do: **Send**, **Steer Claude**, or **Queue message** (with a list icon); when it is off, the reason shows under the message box.

Steer applies only while Claude answers a message: a chat turn, or an agent turn when Claude builds. Every other case queues, with **Steer** chosen too: a step's guidance, Check my work, the final check, a takeover and the moment before it starts, a chat turn while a takeover of the remaining steps waits for your answer, a turn that Tandem is stopping, a turn that Claude Code started by itself (after background work, for example), and every message that starts with `/`. A steered message that the turn can no longer take, because it ended meanwhile, waits in the queue instead. A file the helper cannot read shows its error, and that message is not sent. `crates/tandem-claude/src/queue.rs` makes this choice, and `crates/tandem-claude/src/view/composer.rs` decides Send, Stop and the queue's text.

**How the helper keeps a steered turn open.** The helper pushes a steered message into the running SDK query as another user message with `priority: 'next'`, so Claude Code takes it at its next step. Each user message the helper sends carries a uuid, and each result Claude Code returns lists the messages it consumed in `user_message_uuids`. The helper ends Tandem's turn, with one `turn_finished`, only once every message of the turn, the first and each steered one, was consumed. A result without uuids goes on when its `queued_turn_count` is above 0, and a result with neither field ends the turn. Between two results of one turn, Claude shows as working and Stop stays.

**Stop after a steer.** When the turn had steered messages, Stop interrupts with `cancelQueued`, so Claude Code drops the messages it has not read. The turn ends as `interrupted`. When a steered message went unread, the chat notes `Claude stopped before reading your last message.`, or `Claude stopped before reading your last <n> messages.` for several. The unread messages stay in Tandem's transcript. If Stop comes while Claude Code is between two results with nothing left to answer, no further result comes, so the helper ends the turn itself.

**The queue.** Queued messages wait above the message box, oldest first, under a heading: `<n> queued · sends when Claude finishes` while Claude works, `<n> queued · paused` when the queue is paused, and `<n> queued` otherwise. Each row shows the message's first line, cut to 80 characters, or the names of its files, then its chips and × to take it out. A click on a row puts the message back in the message box, above what you had typed and with its files before yours, and takes it out of the queue. The rules:

- The queue belongs to the conversation and lives in the controller's state. It is not saved, so it is lost when Tandem quits.
- A turn that completes or stops sends the next queued message, one turn at a time, unless the queue is paused.
- Stop pauses a non-empty queue, and so does a turn that ends with an error.
- Queueing a new message resumes a paused queue.
- **Send now**, beside the heading while Claude is idle, resumes the queue and sends its next message.
- The queue clears when the conversation's active task changes.

A queued message goes with the Model, Effort and Permissions chosen when it is sent. If Tandem refuses it then, the error says why, a message that did not reach the transcript goes back to the front of the queue, and the queue pauses.

## Sessions and resume

Each conversation has its own Claude Code session and its own helper, so conversations run at the same time, also in one project. A conversation that is idle and not shown for a minute closes its helper; showing it again resumes the session. A takeover waits while another conversation of the project runs a turn, a subagent or a workflow, or a turn Claude Code started by itself (background shells do not count), and the project's other conversations wait while a takeover runs. Restarting Tandem, **Reconnect**, switching **Use my Claude Code setup**, and switching Permissions to or from Bypass resume the session too, so Claude remembers the conversation.

If Claude Code can no longer find the session, Tandem starts a new one and opens your next message with a short recap: the goal, the plan's steps marked done or active, and the last six messages. Tandem's own transcript is not affected.

**Stop** (⌘. or the composer's square stop button beside Send) interrupts the running turn and notes `Stopped.` in the chat. It also pauses the queue of messages sent while Claude works (see [Messages while Claude works](#messages-while-claude-works)). Claude Code then also stops the subagents, shells and workflows that the turn started, because Tandem does not ask it to spare them. The panel's stop buttons stop one at a time, also after the turn. A turn interrupted by a restart or a crash is never replayed.

## Architecture

```
crates/tandem (GPUI app)      Shell (Agents | Code), ConversationView, Conversations registry, Settings
   │  Command ▲ Signal (state snapshot changed, questions about open buffers)
   ▼         │
crates/tandem-claude          Companion controller on its own thread
   │                            └ tandem-core: chat store (SQLite), takeover snapshots
   │  wire protocol v1: newline-delimited JSON over stdio
   ▼
crates/tandem-claude/helper   Node helper (plain JavaScript ES modules, no build step)
   │  @anthropic-ai/claude-agent-sdk 0.3.346
   ▼
Claude Code 2.1.346 (bundled with the SDK) → your Claude subscription
```

**The window.** Each window has one `Shell`, which shows the Agents view or the Code view, and one `ConversationView`, the chat that both views show. The Code view is the project's `Workspace`, the editor, which the Shell makes the first time that it shows the project's Code view.

**The Conversations registry** (`crates/tandem/src/conversations.rs`) is shared by every window. It runs one `Companion`, and so one helper and one Claude session, for each conversation that a view shows or in which Claude works, so conversations run at the same time. The project's `Workspace`, when it exists, is the host that answers the questions of the project's conversations about open buffers. Without a `Workspace`, Claude reads the files on disk. A conversation that no view shows and that is idle for 60 seconds closes its helper. When a view shows it again, it resumes its session.

**The helper** (`crates/tandem-claude/helper`) wraps the Claude Agent SDK. It keeps one long-lived SDK session per task in streaming-input mode, so the same session serves discuss, guided, check, takeover and agent turns. A `PreToolUse` hook applies the tables above on every tool call, for the turn's policy and permission mode. Outside Tandem's turns (background subagents and workflows that go on after their turn, and turns Claude Code starts by itself) the hook and `canUseTool` use the conversation's standing rules, from `open_session` (its `policy` and `permission_mode`) and `set_standing`: the policy is `agent` where Claude builds and `discuss` where you do, and the permission mode is yours. There only the policy lets Claude edit; Bypass does not. A turn that runs keeps its own rules for every call, background work's included. While work runs outside a turn, the helper puts Claude Code in the standing mode as it does for a turn. Claude Code obeys a hook's refusal in every permission mode, so an edit outside the project is refused in Bypass too. Before each turn the helper sets Claude Code's permission mode: `default` (`acceptEdits` for a takeover and an agent turn) in Ask, `auto` in Auto and `bypassPermissions` in Bypass; a session is started with `allowDangerouslySkipPermissions` only when it is opened in Bypass. The SDK's `canUseTool` callback forwards what still needs approval to Tandem as a permission request, and in Bypass allows it instead. Tandem's own tools are an in-process MCP server named `tandem`:

| Tool | What it does |
| --- | --- |
| `propose_plan` | Shows the plan card (goal, "done when" criteria, steps) |
| `show_step` | Shows guidance for the active step at the help level Tandem named: the summary, the reason, where the change goes (`where` in words, or `location` with the line for a beginner edit), the code, pseudocode or command, and the explained parts |
| `report_check` | Reports the verdict on one step or on the whole task |
| `step_done` | Records a finished step during a takeover |
| `read_editor_buffer` | Reads a file as it is in the editor, including unsaved changes |

Each tool call is forwarded to Rust and answered there, so validation lives in one place and Claude gets an error it can correct. The helper's modules are `frames` (framing), `env` (scrub), `auth` (account gate), `policy`, `activity` (transcript labels, tool call details and results), `jobs` (the subagents, shells and workflows Claude Code runs), `usage` (context size, prompt cache and plan limits), `naming` (the task name from Claude Haiku), `attachments` (attached files as content blocks), `questions` (Claude's AskUserQuestion questions and the answers that go back), `tools`, `session` and `host`; `main.mjs` is the entry point and writes only protocol frames to stdout.

**Code Mode.** Every chat session runs in Claude Code's Code Mode, with no setting to turn it off. The helper turns it on with `settings: { env: { CLAUDE_CODE_EXPERIMENTAL_CODE_MODE: '1' } }` in the session's options, because Claude Code takes this switch from an SDK app only in the env block of its flag settings (the SDK's `settings` option, the CLI's `--settings`), not from the process environment. Each tool call inside a script still reaches Tandem one by one. The SDK reports it as its own tool call with its real tool name, so the `PreToolUse` hook, `canUseTool`, the transcript's activity lines and the permission cards see it as they would outside a script. When Claude Code cannot start Code Mode (an older model, or an account without it), the session uses the ordinary tools and Tandem shows nothing about it. Task naming does not use Code Mode: it runs Claude Haiku with no tools.

**Wire protocol v1.** One JSON object per line, UTF-8, at most 8 MiB per line, each with `"v":1` and a `"type"`.

| Direction | Frames |
| --- | --- |
| Tandem → helper | `hello`, `open_session` (folder, session id or the id to resume, setup switch, model, effort, permission mode (also the standing mode for work outside a turn), standing policy (`agent` where Claude builds, `discuss` where you do), system prompt addition), `turn` (text, policy, model, effort, permission mode, attachments (absolute paths)), `steer` (text and attachments for the running turn; `no_turn` when none can take it), `interrupt`, `refresh_usage` (fetch the plan's usage now), `set_standing` (the policy and permission mode for work outside a turn after Who builds or the permission mode changed; it replies at once, and a running turn keeps its own rules), `close_session`, `shutdown`, `name_task` (folder and the task's first message; its reply carries the title, possibly seconds later), `stop_job` (a job's id: stop that subagent, shell or workflow), `read_job_output` (a shell's id; its reply carries the end of its output), and `response` (the answer to a tool, permission or question request; a question's answer has `answers` and `previews` by question text, or `dismissed`) |
| helper → Tandem | `reply` to each command (`ok` with data, or an error code: `bad_request`, `no_session`, `busy`, `no_turn`, `auth_refused`, `resume_failed`, `spawn_failed`, `timeout`, `unsupported`, `attachment`, `internal`; the `open_session` reply carries the account, the models and `commands`, Claude Code's slash commands with name, description, argument hint and aliases); `event`: `turn_started`, `text_delta`, `assistant_text`, `activity` (a tool call: label, tool use id, tool, the subagent call that made it, and its input in a shape per tool), `tool_result` (the call's output, cut to its first and last lines when long), `jobs` (the work Claude Code runs beside the conversation, the whole list each time it changes: id, kind `agent`, `shell`, `workflow` or `other`, description, the tool use id of the call that started it, subagent type, background, start time, last tool, Claude Code's status line, and for a workflow its done, failed, queued and total agents, its phases (title, done, failed and total agents) and its running agents (label, agent type, start time and last tool)), `subagent_text` (a subagent's prompt, text, thinking, background report or how it ended, by the tool use id of its Agent call, cut to 16 000 characters), `unprompted_turn_started` and `unprompted_turn_finished` (the start and end of a turn Claude Code runs by itself), `progress` (thinking, responding, calling a tool, compacting or working), `usage_context` (context tokens used of the window; from Claude Code's own count also `categories`, what fills the window by Claude Code's category ids, and `auto_compact_at`), `cache` (when the last main response's request went out and the cache TTL it wrote), `limits` (the plan's 5-hour, weekly and per-model weekly windows), `session_info` (the model), `commands` (the slash commands, which replace the list Tandem has), `notice`, `permission_mode_fallback`, `auth_refused`, `permission_cancelled`, `question_cancelled`, `turn_finished` (`completed`, `interrupted` or `error`), `session_closed`; `request`: a `tool` call, a `permission` question, or a `question` (Claude's AskUserQuestion: each question's text, header, `multi_select` and options with label, description and HTML `preview`) |

The reference conversation in `crates/tandem-claude/helper/test/fixtures/contract.jsonl` is replayed against the helper by the Node tests and decoded by the Rust tests, so both ends agree. Fields added to events after the first release are read leniently on the Rust side: a damaged one is dropped instead of closing the connection, and an older Tandem ignores the events it does not know. A `turn` or `steer` frame without attachments has no `attachments` key, as a `turn` had before, and a damaged `commands` list reads as empty.

**Context, cache and limits.** After the session opens and after each turn the helper asks Claude Code for the context size (`getContextUsage`); while a turn runs, each main response's usage gives a live figure. A context answer that comes back after a newer figure (a later response, or the answer to a later ask) is dropped, and an empty context before the session's first response counts as no figure. Claude Code's answer (`detail: 'summary'`) also lists what fills the window and where auto-compact runs; the helper sends these with the figure as `categories` (id, name, tokens and kind: used, free or buffer) and `auto_compact_at`, and leaves out deferred tool schemas, which sit outside the window. With `summary`, Claude Code estimates the fixed parts locally and takes the messages from the last response's real usage, so asking after every turn makes no API request (`full` would make a token-count request per category). A live figure carries no categories: Tandem keeps the last ones and counts the messages as what the live figure leaves after the other parts. A figure from an older helper has none, and the card shows no breakdown. The prompt cache follows Claude Code's own ledger: a main response is stamped with the time its request went out, keeps the TTL its cache writes had (a 5-minute write wins, then a 1-hour one; a response that wrote nothing, or wrote without saying which TTL, keeps the previous TTL; without either, the subscription default of 1 hour), and the cache stays warm for that TTL. The message Claude Code makes up for an API error (model `<synthetic>`, such as after a rate limit) carries no real usage, so it changes neither the context nor the cache. Plan limits come from Claude Code's rate limit events and from its experimental usage call. The helper makes that call when the session opens, every 60 s while it stays open, and when Tandem sends `refresh_usage` (its window became active), unless the last call started less than 10 s before. Only one call runs at a time; one that has not answered after 30 s no longer holds back the next. A call that is missing or fails changes nothing: the last figures stay, and before any figure nothing is shown instead of a guess. A model's weekly limit is one ring whatever the case of its name in either source (`Opus` from a rate limit event, the usage call's own label).

**`tandem-claude`** (Rust) finds Node (`PATH`, then nvm installs from the newest, then `/opt/homebrew/bin/node` and `/usr/local/bin/node`) and the helper, spawns the helper in its own process group with the scrubbed environment, and reads its frames (`install.rs`, `protocol.rs`, `client.rs`). The `Companion` controller (`companion.rs`, `guided.rs`, `takeover.rs`) runs on its own thread. It owns the helper and the task state, saves through the shared store, and publishes an immutable `ChatState` snapshot that the panel renders. The UI drives it only with commands (send, stop, choose guided, check my work, take over, keep, undo, and so on). `prompts.rs` holds the text Tandem adds to Claude Code's system prompt and each turn's message. `view.rs` holds the panel's decisions (which buttons show, the step card, its code blocks with their explained parts, where Open file goes, the changes card) as pure functions, so they are tested without a GUI. Every controller test drives the scripted `tandem-fake-helper` binary instead of Node and Claude.

**`tandem-core`** holds the domain and storage: `chat` (tasks, plans, guidance, checks, change sets, preferences, and the rules that validate plans and guidance), `breakdown` (where explained parts occur in code), the chat store, and `takeover` (snapshot, diff, keep, undo).

**Storage.** The state folder holds `workspace.sqlite` at schema 6. Next to the editor's tables (`workspace`, `draft`, `settings`, `project_tools`), schema 6 adds `chat_task` (one row per task with its phase, mode, plan, current step, session id and whether it was closed; tasks saved before tasks could be closed read as open), `chat_selection` (the selected task per project), `chat_item` (the transcript), `chat_guidance` (guidance per task, step and level) and `chat_change_set` (each takeover's files and decisions). Guidance is stored as JSON; `where` and `location` are optional fields, so guidance saved by earlier versions still loads. Tool call items likewise gained optional fields (tool use id, tool, parent call, input detail and result), so transcripts saved earlier still load and earlier versions still read new ones. Preferences are saved in `settings` under `chat_prefs`, and the pane layout (which side the file tree and the chat are on, and their widths) under `pane_layout`. The window's opacity and blur and the fonts (the text and code defaults and each area's own values) are saved in `settings` under `appearance`; fonts saved per pane by earlier versions are converted when read. Upgrading an older database first writes a backup next to it; tables from the earlier Codex-based design stay in an upgraded database untouched, and their tasks are not shown.

## Environment switches

| Variable | Effect |
| --- | --- |
| `TANDEM_CLAUDE_HELPER_DIR` | Development only: use the helper in this folder instead of `crates/tandem-claude/helper`. A packaged app always uses its bundled helper. |
| `TANDEM_CLAUDE_OFFLINE=1` | Never start the helper. The chat shows `Claude is unavailable` and everything that needs Claude is disabled; the editor, Keep and Undo still work. Used for checking the UI by hand without using the subscription. |

## Known limits

- Several windows in one Tandem process; a second Tandem cannot open the same state folder. Each conversation runs one turn at a time; a takeover needs the project's other conversations to be idle: no turn, no subagent or workflow, and no turn that Claude Code started by itself. Background shells do not count.
- Window sizes and positions are not restored: a window that comes back at launch opens at its default size in the middle of the screen.
- A takeover's changes card can list files that a shell running in the background of another conversation changed during the takeover.
- When another conversation's last background subagent or workflow ends just before a takeover starts, Claude Code can still start a turn by itself there. Tandem stops that turn at once and shows `Claude is taking over in another conversation of this project, so Claude stopped here. Send a message when it finishes.`; a tool call it made before the stop is not undone.
- Each open conversation runs its own helper and asks for the plan's usage every minute.
- The plan is fixed once Build starts; a different plan needs a new task.
- Undo does not cover ignored files, cannot restore files over 2 MiB, and does not track files over 64 MiB. A project with more than 20,000 files that are not ignored cannot be taken over.
- The editor is read-only and saving is paused while Claude edits files.
- Read-only shell commands are allowed without a card even when they read outside the project.
- Permission cards have no "always allow"; Claude Code's sandbox option is not used.
- Claude's questions come one call at a time: a call that comes while the dialog waits is dismissed. A question cannot be skipped while the others are answered.
- A preview is a native WebKit view over the window, so a notification or menu that opens over the question dialog is drawn under it.
- Keep and Undo cover takeovers only. Commands that Claude runs in other turns, its edits when Claude builds, and in Bypass its edits outside a takeover have no snapshot and cannot be undone in Tandem.
- The project-folder rule covers Claude Code's edit tools. Shell commands are not checked this way and can write outside the project.
- Tandem tells MCP tools that edit files apart by their name and input (see [What Claude may do](#what-claude-may-do)). An MCP tool that changes files under another name, or without a path in its input, is not refused where you build.
- Switching Permissions to or from Bypass reopens the Claude session and waits until Claude is idle.
- Commands that Claude runs see saved files only; unsaved buffers reach Claude only through `read_editor_buffer`.
- The text you have typed but not sent, and the files attached to it, are not saved.
- The queue of messages sent while Claude works is not saved across restarts.
- A steered message that Claude Code drops leaves the turn running until you press Stop.
- Tasks from the earlier Codex-based design are not shown.
- Explanations on hover exist only on the step card; replies and check cards get syntax colours only, and only for lower-case fence tags.
- A code box in the chat that you scrolled inside starts at its top again once its row has scrolled far out of view.
- An Agent line opened in the chat lays out every call its subagent made at once; for a subagent with thousands of different calls, **View** is quicker.
- A subagent's text and thinking are kept only while Tandem runs. After a restart its view shows its tool calls and the result of its call, which for a background subagent is only Claude Code's launch message.
- Agents that a workflow runs show only as lines in the panel; they have no view and no stop button of their own. The panel does not show a workflow script's log lines, which Claude Code does not send to Tandem, and an agent's last tool can be up to 10 seconds old, because between an agent's start and end Claude Code sends a workflow's full progress only every 10 seconds.
- The workflow progress and a shell's output use parts of the Claude Agent SDK that its type declarations do not list (`workflow_progress`, `getTaskOutput`). If an update removes them, the bar shows `Starting…` and the output an error, and nothing else breaks.
- Claude Code does not say when it starts a turn by itself (after a background task ends, for example). Tandem takes the first message of Claude's reply that comes while no turn runs as its start, so the working line and Stop show from then on, and the turn's result as its end.
- macOS on Apple Silicon only. A packaged Tandem contains Anthropic's proprietary Claude Code binary, is for local use on your own Mac, and must not be redistributed; see [third-party-notices.md](third-party-notices.md).
