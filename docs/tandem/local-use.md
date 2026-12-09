# Using Tandem on your Mac

Tandem is a code editor for macOS on Apple Silicon with a Claude chat beside the code. A packaged release contains the editor and the Claude helper, a small Node program that runs Claude Code through the Claude Agent SDK. Claude Code ships inside the release. To use Claude you need Node.js 20 or newer and a Claude subscription; editing works without either. How the chat, the guided build and the takeover work is described in detail in [companion.md](companion.md).

## Install and launch

Building a package and installing it are separate steps. To install a concrete versioned bundle that you have built (see below) or been given for this Mac:

```sh
python3 scripts/macos_release.py verify /absolute/path/to/Tandem.app
python3 scripts/macos_release.py install /absolute/path/to/Tandem.app
open "$HOME/Applications/Tandem.app"
```

`verify` checks every file of the bundle against its release manifest, that the bundled Claude Code binary has the fingerprint pinned in `scripts/release-inputs.json` or one an earlier release was built with (listed there under `earlier_claude_code_binary_sha256`), that the bundle contains no symlinks, and the ad hoc code signature. `install` copies the bundle to `~/Applications/Tandem Releases/<release-id>/Tandem.app` and atomically points the launcher link `~/Applications/Tandem.app` at it. Earlier releases and your data stay where they are, and a receipt is written to `~/Applications/Tandem Releases/installation.json`. The installer refuses to replace an unrelated app or link, and never overwrites the files of a release that may be running: quit Tandem before you launch another version.

This is a local ad hoc signed build. It is not notarized and is not tested on other Macs. It contains Anthropic's proprietary Claude Code binary, so it is for your own use and must not be redistributed; see [third-party-notices.md](third-party-notices.md).

From a terminal, the app's executable also takes options: `tandem [FOLDER] [--state-dir DIRECTORY] [--no-restore] [--runtime-status]`. `FOLDER` opens that project in a window of its own, in the Code view, and does not reopen the other windows. `--no-restore` opens only the main window, in the Agents view, with no conversation selected. `--runtime-status` prints which Claude helper and Node.js Tandem would use, then exits. One Tandem runs at a time: while Tandem runs, a second `tandem` with the same state folder is refused.

## First run

1. **Node.js.** Install Node.js 20 or newer, for example with nvm or Homebrew. Tandem looks on `PATH`, then in nvm's installs (newest first), then at `/opt/homebrew/bin/node` and `/usr/local/bin/node`. An app opened from the Finder or the Dock gets a minimal `PATH`, so a Node.js installed anywhere else is found only when you start Tandem from a shell that has it on `PATH`.
2. **Open a project.** Tandem opens in the Agents view. Press **Open folder…** in the middle of the window, the folder icon above the list of projects, or ⌘O, and choose the project folder. The buttons under **Recent projects** open a folder that you used before. The project shows in the list on the left with its conversation, and the conversation in the middle starts Claude (`Starting Claude…`). A folder argument opens the project in a window of its own, in the Code view, with the chat pane on the right unless you swapped the panes.
3. **Sign in.** If Claude Code is not signed in, the chat shows `Sign in to Claude` with a command. Copy it, run it in Terminal (it is `claude auth login` for the copy of Claude Code inside Tandem), sign in with your Claude subscription, then press **Reconnect**. Tandem never sees your credentials; Claude Code keeps them.
4. **Settings** (⌘, or the gear at the bottom of the activity bar) opens in a window of its own, 860 by 640 points to start with; resize it and its content follows. On the left are a search box, which finds a setting by its name, its description or a related word (for example `transparency` finds the opacity slider), and the pages; on the right the open page shows its settings in cards, one setting per row, and a narrow window stacks each row's control under its name. **Claude** has the connection (`Connected · <subscription> · Claude Code <version>`), with **Reconnect** except while Claude starts or when reconnecting can't help (offline mode, a damaged helper, an incompatible helper), the **Use my Claude Code setup** switch, **Permissions**, the help level per language and the Node.js and helper in use; **Appearance** has the window opacity and blur, under **Agents view** the **Agents sidebar** side and the **Chat width** (**Narrow**, **Medium**, **Wide** or **Full**), and under **Code view** the switch that swaps the panes; **Fonts** the text and code defaults and each area's font; **Editor** the editing switches and snippets; **Language tools** the tools of each language; **About** the version and the recovery folder. Settings is one window for the whole app. Its **Claude** page shows the conversation of the window that was in front last, and **Language tools** shows the tools of that window's project once its Code view has shown; until then it says `Show the Code view of a project to choose its language tools.` Without a conversation, the **Claude** page shows the helper and Node.js found, the sign-in command and your saved choices. The **Claude** preferences, **Appearance**, **Fonts** and **Editor** apply in every window. Close the window with its traffic lights or ⌘W; while it is in front, menu commands and shortcuts act on the window it shows the settings of; it also closes with the last Tandem window.

When Claude cannot be used, the chat says why and what to do, and offers **Reconnect** when it can help (not when Claude is switched off for the run, or when the helper must be reinstalled): `Claude is unavailable` (for example Node.js or the helper is missing), `Claude subscription required` (Claude Code is set up for an API key or another provider; Tandem only works with a Claude subscription), or `Claude stopped`. When Node.js is too old, it names the Node.js it found and its version. If your plan's usage limit is reached, the turn ends with `Your Claude plan's usage limit was reached. Try again later.` Your work is kept in every case, and Tandem never switches to API billing.

**Use my Claude Code setup** is on by default: Claude then loads your Claude Code settings, `CLAUDE.md` files, MCP servers, skills and plugins, and the project's `.claude` folder, as running `claude` in the project would. It applies to every project, so turn it off before you open a project you don’t trust.

## Using the chat

- **Discuss.** The chat is the same in both views: in the middle of the Agents view, and in the chat pane of the Code view. Type in the composer at the bottom of the chat (⌘L focuses it; Enter or the arrow button at the bottom right of the message box sends, Shift+Enter adds a line). The box starts one line tall and grows with your text up to eight lines, then scrolls inside itself. Claude reads your code and researches; short lines such as `↳ read src/cli.rs` show what it looked at. It does not change files. Each conversation keeps the message you have not sent, with its attachments, until Tandem quits.
- **Commands and files.** Type `/` at the start of a message for a list of Claude Code's slash commands. It loads when Claude connects, and holds your own commands and skills when **Use my Claude Code setup** is on. Type `@` and part of a file name to attach a project file, or `@~/` or `@/` to pick a file anywhere on your Mac, one folder at a time. Up and Down move, Enter or Tab picks, and Escape closes the list. The **+** button at the left of the message box opens the file picker, and files dropped on the box attach too. Attached files show as chips above the message; × takes one off. Claude reads text files up to 256 KB; PNG, JPEG, GIF and WebP images up to 3.75 MB; and PDFs up to 10 MB. One message takes at most 10 files and 16 MB, and may be files alone. A file outside the project needs no permission card, and Claude's edits outside the project are still refused.
- **Code in the chat.** Commands, edits, written files and code in Claude's replies show in boxes of at most 16 lines that scroll inside themselves, and sideways for long lines; the wheel goes back to the chat once a box reaches its end. **Copy** in a box's corner (or on a tool call's line) shows a check mark and `Copied` for about a second.
- **Tool calls.** Each tool call starts with an icon of its tool: a terminal for commands, pages for reads, edits and written files, a magnifier for searches, a globe for the web, a robot for a subagent, the Model Context Protocol logo for MCP tools, and a wrench for any other tool. The same call repeated in a row, with the same input and result, shows once with `× <count>` after its line.
- **Latest message.** While the chat is scrolled to its very bottom it keeps the latest message in view as Claude replies and works. Scroll up to read and it stays put until you scroll back to the bottom. Sending a message, and opening or switching a task, goes to the latest message.
- **Plan.** Claude proposes a plan card with the goal, the "done when" criteria and small steps. Ask for changes in the chat, then choose **I’ll write it** (you write the code, Claude guides) or **You do it** (Claude builds it).
- **Guided build.** While a step is open the chat has two tabs under its header, **Chat** and **`Step <n> of <total>`**. The Step tab shows the step and fills the chat down to the message box: what to do and why, the code (Beginner) or pseudocode (Intermediate), and explanations of its parts, shown when you point at a part, or all at once with **Explain the parts**. **Copy** copies the code or command, **Open file** opens the step's file (at the Beginner level at the line of the change, with the lines to replace or remove selected), and **Open terminal** opens the terminal for a command step. Write the step, then press **Check my work** (⌥⌘C). A pass moves to the next step and Claude prepares its guidance; otherwise the verdict card lists what to fix, and why. On the Chat tab a bar above the message box keeps the step's title, which opens the Step tab, and **Check my work**. The chat opens the Step tab when Claude has prepared a new step, and the Chat tab when you send a message or press a button that starts Claude, so its answer is in view. Change the help level with `Help: <level> ▾` on the card or in Settings.
- **Takeover.** **Do it for me** lets Claude do the active step, and **Build the rest for me** every remaining step. Tandem first saves your unsaved files, because Claude edits the files on disk. While Claude works the editor is read-only and ⌘. stops it. Afterwards a card lists each file Claude created, modified or deleted, with **Keep** and **Undo** (and **Keep all**, **Undo all**). Undo cannot restore ignored files, such as anything in `target/` or `node_modules/`, or files over 2 MiB.
- **Done.** When the task meets its "done when" criteria, the second tab becomes **Task complete**; its card offers **Commit** and **Commit & push** in a git project (Claude writes the message and runs git, asking first as **Permissions** says) and **Close conversation**, which marks the conversation closed and keeps its chat open.
- **Who builds.** The **Who builds** button under the message box chooses **I build** (the plan, the steps and the takeovers above) or **Claude builds**. When **Claude builds** is chosen, Claude does the work as in Claude Code: it edits the project's files directly and runs commands as **Permissions** says. There is no plan, no step card and no Keep or Undo; use git to undo its changes. A change applies from the next message, and at once to the work Claude goes on with in the background after its reply (subagents, workflows and the replies Claude starts by itself). Under **Claude builds** that work edits the project's files as Claude's turns do; under **I build** its edits are refused, also in Bypass.
- **Permissions.** The **Permissions** button under the composer chooses **Ask**, **Auto** or **Bypass**. In **Ask**, the chat shows each command Tandem does not allow by itself with **Allow** and **Deny**; ⌥⌘↩ and ⌥⌘⌫, or **Chat → Allow Request** and **Deny Request**, answer it from the keyboard. In **Auto**, Claude Code asks only about risky actions. In **Bypass**, nothing asks, and Claude may edit project files in any turn; outside a takeover there is no Undo for that. Claude's background work after its reply follows the same choice, but Bypass does not let it edit where you build.
- **Tasks.** The task button in the chat header (the active task's title, with a ▾) lists the project's tasks and **New conversation** (also in the **Chat** menu). In the Agents view the chat has no header, because the list on the left shows the conversations. A new task is named in a few words by Claude Haiku from your first message. Conversations run at the same time. A conversation that works shows `working` in the menu, and one with a permission card or Claude's questions shows `waiting for you`. The **Model** and **Effort** buttons under the composer choose the Claude model and effort for the next message.
- **Usage.** The rings under the message box show the context, the 5-hour and weekly limits (and a model's own weekly limit, such as Fable) and the prompt cache, whose ring starts full when Claude writes the cache and empties as the cache nears expiry, grey once it is cold. Click a ring (or Tab to it and press Space) for its figures: when a limit resets, when the cache goes cold, or, for the Context ring, the whole context window with a bar and a row for each part that fills it (system prompt, tools, memory files, skills, messages, free space and the autocompact buffer). Tandem fetches the plan's usage every minute and whenever you come back to its window, so use of the same plan in the `claude` CLI shows up too.
- **Working.** While Claude works, the last line of the chat shows Claude's spark turning, what Claude is doing and for how long. In the Agents view a small spinner beside a conversation shows that Claude works there, and a dot in the warning colour that it waits for you, on a permission card or Claude's questions. When background work ends, Claude can reply by itself; that reply shows the same line and the stop button.
- **Questions.** When Claude asks you something, a dialog shows its questions one at a time, with an option's preview on the right. Choose with the mouse, or click in the dialog or press Tab and then use the keys 1 to 4, add **Your own answer** if you like, and press Enter to move on and to submit. **Dismiss** or Escape lets Claude go on without your answer.
- **Background work.** Claude can start subagents, shells that run in the background, and workflows (a `/build` skill, for example, runs one). While any of them runs, a panel above the message box lists them, also after Claude's reply has ended. Each workflow stays until it ends, also one that Claude starts from a script. It has a bar of its finished agents out of the agents it has started so far (so the bar can move back when the workflow adds agents), its failed and queued agents, the progress of each phase when it has two or more, and its running agents with their type. Each subagent shows what it does and for how long. `1 shell` or `N shells` opens the list of shells; click one to see its latest output (its last 8 KB, read once a second). The square button on a line stops that workflow, subagent or shell, and the panel goes away when they all stop. Background work counts as Claude working: Tandem does not close the conversation when it is idle, and Quit and closing its window ask first.
- **Subagents.** **View** on a subagent's tool call, or on its line in the panel, shows what the subagent does: what Claude asked it, its text and thinking, and its tool calls, live while it runs. It is read-only, because only Claude can message a subagent. **Back** returns to the conversation. Tandem keeps a subagent's text only while it runs; after a restart its view shows its tool calls and the result of its call. Agents inside a workflow cannot be opened.
- **While Claude works.** Send stays enabled while Claude works, and Enter sends too. Settings → **Claude** → **While Claude works** chooses what happens: with **Steer** (the default) Claude reads your message at its next step, in the same turn; with **Queue** the message waits above the message box and goes as the next turn when Claude finishes. Guided steps, checks, takeovers, a reply that Claude starts by itself and messages that start with `/` always queue. A click on a queued message puts it back in the message box, and × takes it out. Stop pauses the queue, and **Send now** sends it. The queue is lost when Tandem quits.
- **Stop.** While Claude works, a square stop button shows beside the arrow button in the message box. ⌘. or that button interrupts Claude at any time. Claude Code then also stops the subagents, shells and workflows that Claude started. After Claude's reply has ended, the panel's square buttons stop them one at a time.
- **Quit and close.** While Claude works in a conversation or a command runs in a terminal, ⌘Q asks first, for example `Claude is working in 2 conversations. Stop them and quit?` or `A command is running in 1 terminal. Stop it and quit?`. Work that Claude started in the background counts too, and **Stop and Quit** or **Stop and Close** stops it. **Stop and Quit** stops them and quits within about 4 seconds, and **Keep Running** (Escape) lets them go on. A window that closes asks the same about the conversations of its projects and its terminals, with **Stop and Close**. The main window counts every project that has no window of its own. With no conversation working and no command running, Tandem quits, and a window closes, without a question.

## Editor basics

In the Agents view a folder that you open shows its conversation; ⌘E, or **Code** in the title bar's switch, shows the project's editor, the Code view. ⌘O and **Open Folder…** open a folder in the view that shows, and so does **File → Recent Projects…** (⌃R) in the Code view, a list you can search by folder name and pick from with the keyboard (projects that share a folder name also match the end of their path that tells them apart, such as `work/api`). In a project's own window they open another folder in the main window, or in that folder's own window when it has one. A project is in one window at a time. The main window shows every project. **Open in new window** (the icon beside a project in the list) and **File → Open Folder in New Window…** (⌥⌘O) open a project in a window of its own; while a command runs in the project's terminal, Tandem asks first, because the move stops it. A folder argument also opens the project in a window of its own, in the Code view. **File → Show Main Window** (⇧⌘N) brings the main window to the front, or opens it when it is closed. On the next start Tandem reopens the windows that were open at quit, each in its view and with its conversation. Their sizes and positions are not restored. Files open in tabs (at most 32), each with its own undo history while it is open. Unsaved changes are checkpointed in the recovery profile without saving the project file, and come back after a restart (`Recovered unsaved draft · Review before saving.`). Closing a file with unsaved changes asks first; Return keeps editing, and **Close and keep draft** closes it and keeps the draft. **View → Compare with Disk** (⇧⌘D, or **Compare with disk** at the right end of the tab bar) compares a buffer with the file on disk; **View → Use Disk Version** (or the **Use disk version** button when the file changed on disk) is explicit and undoable in that session. When a file changed on disk under your edits, your draft is kept for comparison, and **File → Save Copy…** (⇧⌘S, or the **Save copy…** button beside **Use disk version**) saves it elsewhere. Files must be UTF-8 text up to 2 MiB.

The window follows VS Code's layout. The title bar holds the traffic lights, the command center (a search field in the middle) and, on the right, three switches that show and hide the file explorer, the panel below the editor and the chat. The activity bar on the window's edge beside the file tree has **Explorer**, **Search**, **Chat**, **Problems**, **Terminal** and, at the bottom, **Settings**; it moves with the file tree when the panes are swapped. Explorer and Search hide the file tree when it already shows their view; the others show and hide what they name. Tabs show a file icon, a dot for unsaved changes and a close button when you point at them, with **Save** and **Compare with disk** at the right end of the tab bar; point at a tab to see the file's path. The status bar shows the open file's errors and warnings (click for **Problems**; a dash means the file has not been checked yet, or no language tool runs for it), then the git branch. Errors show in a notification that stays until you close it; short notes, such as “Open a file first.”, hide by themselves. An error’s notification says first what didn’t happen and what to do, and below that the system’s own message. A notice about Settings shows in the Settings window while it is in front. The file tree, the editor, the panel below the editor and the chat are floating panels with rounded corners. Settings (⌘,, or **Settings** in the activity bar) opens in a window of its own; close it with its traffic lights or ⌘W. Long lines do not wrap unless you turn on Settings → **Editor** → **Wrap long lines** (⌥Z does the same from the editor); the choice is kept for every project. Each scroll direction moves only what scrolls that way: a horizontal wheel or swipe scrolls wide code, paths and the tab bar sideways, a vertical one scrolls the page or list around them, and a scroll bar shows under anything wider than its space. Point at an icon to see its name and, when it has one, its shortcut.

The panel below the editor has two tabs: **Terminal**, your own shell in the project folder with 2,000 lines of scrollback, started only when you open it, and **Problems**, the open file's problems, with **Check now**, and navigation results. The bin icon in the panel's header stops the terminal (while a command runs, Tandem asks first, and Return or Escape keeps it running), and the close icon hides the panel (⌘J). Language tools for Rust, Python, Java, Swift, JavaScript and TypeScript (with JSX and TSX), Vue, Svelte, HTML, CSS and JSON are enabled per project in Settings → **Language tools**, each after a notice that it runs with your user permissions; enable them only for projects you trust. Tandem uses servers already installed on your Mac and shows the install command for any that is missing; the README lists them. Each language has a card there with what Tandem found and its trust button, and **Recheck installed tools** looks for them again. **Format Buffer** (⇧⌥F), **Document Symbols…** (⇧⌘O) and **References at Cursor** (⇧F12) are in the Code menu and the command palette, not in Settings.

In the Agents view, ⌃`, ⌘J or the terminal icon at the right of the title bar shows the terminal pane beside the conversation: a shell of its own in the selected project's folder, separate from the Code view's. It fills the pane's height; drag its left edge to resize it.

The terminal runs your own shell: the one your account uses (`$SHELL`, zsh on a standard Mac), started as a login shell the way Terminal starts it. So it reads your startup files (for zsh `~/.zshenv`, `~/.zprofile` and `~/.zshrc`) and has your prompt, aliases, functions and `PATH`. Programs in it see `TERM=xterm-256color` and `TERM_PROGRAM=Tandem`. Programs' colours are drawn: the 16 standard colours (in shades chosen for Tandem's dark and light looks), the 256-colour palette and 24-bit colour, and bold, dim, italic, underlined, struck-through and inverse text. Text and background in the default colours follow Tandem's look. Programs see `COLORTERM=truecolor`, and `CLICOLOR=1` makes `ls` colour its output. While the terminal has focus, Tab and ⇧Tab go to the shell instead of moving the focus: Tab completes commands and file names, and when several match, zsh lists them under the prompt, as in Terminal. Opening the terminal puts the keyboard focus in it, so you can type straight away, whether you use ⌃`, **Terminal** in the activity bar or the panel, ⌘J when the panel was hidden on the Terminal tab, or **Open terminal** on a step card. Hiding it with ⌃`, ⌘J or the panel's close icon while you type in it returns the focus to the editor.

The terminal's cursor is a block that blinks while the terminal has focus, half a second on and half a second off, and stays solid while you type or output arrives. With Reduce motion on in System Settings → Accessibility → Display, it doesn’t blink. When the terminal loses focus, or another app is in front, it is a steady outline. Programs can change its shape, for example to a bar or an underline, or hide it, as full-screen programs do. It is also hidden while you scroll back far enough that its line is off screen.

The file tree is on the left of the editor and the chat on the right. **View → Swap File Tree and Chat**, or the switch under Settings → **Appearance** → **Code view**, puts the chat on the left and the file tree on the right; choose it again to swap back. Drag the divider between the editor and a pane to resize that pane, and double-click the divider to return the pane to its default width. The file tree can be 160 to 600 pixels wide and the chat 280 to 900, and the editor always keeps at least 360, so in a small window a pane can be narrower than you set it until the window grows again. Each pane keeps its width when the panes are swapped. The layout is the same for every project and is saved in the state folder, so it survives a restart.

With language tools on, rest the pointer on a name in the editor to see a tooltip: its signature, highlighted like the code in the editor, above its documentation. An error or a warning shows in the same tooltip, in a block of its own colour, as soon as the pointer is on the underlined text. The tooltip opens only while the pointer is on that text itself, never from the empty space beside a line, and closes when the pointer leaves it. Move the pointer onto the tooltip to scroll it or to select and copy its text (⌘C); a click or a scroll outside it, or any other key, closes it. **Show Hover** (⌘K ⌘I) opens the same tooltip for the name at the cursor, wherever the pointer is; it stays until you press a key such as Esc, or click or scroll outside it. On a space, or a name the language server has nothing to say about, a notification says `No information for this symbol.`

The completion list opens while you type a name, after a character the language server completes on, such as `.`, or with ⌃Space. Each entry has an icon for its kind, and the selected entry's documentation is shown beside the list. ↑ and ↓ move the selection, Tab or Enter inserts the entry, and Esc closes the list. An entry may also add an import to the file, when the language server offers one. The snippets of the file's language join the list once you type, or at once with ⌃Space. An inserted snippet frames its placeholders in the text and fills the one you are in with the accent colour: Tab and ⇧Tab move to the next and the previous placeholder, a placeholder with choices lists them, and Esc stops filling in the snippet. A placeholder that appears twice gets the text you typed when you leave it. **Insert Snippet…** (in the Code menu and the command palette) lists every snippet of the file's language and puts the selected text into the snippet you choose. Your own snippets go in `snippets/` in the state folder, which Settings → **Editor** → **Reveal snippets folder** opens: `<language id>.json` (for example `rust.json`, `python.json` or `typescriptreact.json`) for one language and `all.json` for every language, in VS Code's snippet format, with comments allowed. Tandem reads them again when you change them, lists them before the built-in snippets and leaves out a built-in snippet that has the same prefix as one of yours. While you type the arguments of a call, a card above the cursor shows its signature with the current parameter highlighted; ⇧⌘Space (**Trigger Parameter Hints**) asks for it, and Esc closes it. ⌥↑ and ⌥↓ show the other signatures when there are several.

Typing follows the rules of the file's language. Brackets and quotes close as you type, but not inside strings and comments. In html, javascriptreact, typescriptreact, vue and svelte files, the `>` of an open tag adds its close tag after the cursor (`<div>` becomes `<div>|</div>`, with the cursor at `|`), but not for a void element such as `<br>` or `<img>`, nor for a tag that ends in `/>`; typing `</` completes the nearest tag that is still open. Indentation uses the step the file already uses (tabs, or 2, 4 or 8 spaces) or, in a file without indented lines, the language's: 4 spaces for Rust, Python, Java and Swift, and 2 for JavaScript, TypeScript, Vue, Svelte, HTML, CSS, SCSS, Less, JSON, TOML and Markdown. A closing bracket typed alone on its line moves to the indentation of the line that opened it. In Python, the line after `return`, `pass`, `break`, `continue` or `raise` starts one level out, and an `elif`, `else`, `except` or `finally` line moves out one level when you type its `:`. Enter continues a `///` doc comment in Rust and Swift, `//!` in Rust, and the ` * ` lines of a `/** … */` comment. These corrections are made right after the keystroke as their own undo step, and only with one cursor. When the cursor rests on a name, its other uses in the file are tinted and marked on the scrollbar, the places that change it more strongly; in a file without a language server, the same word is highlighted wherever it stands as a whole word.

**Rename Symbol…** (F2) opens a box under the symbol at the cursor with its name selected: type the new name and press Enter to rename it everywhere, or Esc to cancel. **Quick Fix…** (⌥↵) opens a menu of the language server's fixes and refactorings for the cursor or the selection, and **Organize Imports** (⇧⌥O) has the language server organize the file's imports. Their changes go into the files' tabs, unsaved, so you can review them and save; a file that is not open is opened in a tab. Either every file changes or none does, each in one undo step, and a change that would create, rename or delete a file, edit a file outside the project, or need more than 32 tabs is refused. With **Format on save** on in Settings → **Editor** (it is off by default), ⌘S, **File → Save** and the tab bar's **Save** format the file with its language server before saving it. **Save All** and the save before a takeover do not format, and a formatter that fails or takes more than 3 seconds does not stop the save. Type and parameter-name hints are drawn at the end of the line in a muted italic, for example `total: f64  (side:, label:)`: the types the language server works out first, then the names of the parameters that the line's arguments go to. Settings → **Editor** → **Hints at the end of lines** has a switch for each kind, **Type hints** and **Parameter names**, and both are on. The **Outline** section at the bottom of the Explorer (**View → Show Outline**) lists the open file's symbols, with the one the cursor is in selected; click a symbol to go to it. ⌘T opens the command center with `#` typed: type part of a name to find the symbols of the whole project, from the active file's language server. While the language server searches, a spinner shows in the search field; when it cannot search, the list says why. **Go to Type Definition** (no shortcut) and **Go to Implementation** (⌘F12) open the one place they find, or list several in **Problems**. **Show Call Hierarchy** (⇧⌥H) shows the functions that call the one at the cursor as a tree in **Problems**, and **Outgoing** there, or **Show Outgoing Calls**, the functions it calls. Expand a function to list its own calls, and click one to go to it.

Tandem follows VS Code's macOS shortcuts. **Quick Open…** is a dialog in the middle of the window: press ⌘P or click the command center, type part of a file's name and press Enter to open it. The command palette (⇧⌘P or F1) is the same dialog with `>` typed first: it lists every command with its shortcut; type to filter and press Enter to run one. The file explorer keeps its own filter field, which ⇧⌘E shows and focuses.

The same commands are in the menus, with the same names: File, Edit, Selection, View, Go, Code and Chat. **Tandem** has About Tandem, Settings… and Hide Tandem; **Window** has Minimize and Zoom; and **Help** has **Keyboard Shortcuts…**, which lists every command with its shortcut. Items that do nothing in the view in front are dimmed, and toggles such as Toggle Chat show a check mark while on. Sort Lines, Transform to Uppercase/Lowercase and Select Line have no shortcut and are run from the palette or the menus. Four keys differ from VS Code because Tandem already used them: ⌘L focuses the chat, ⌘. stops Claude, ⌥⌘C is Check my work and ⇧⌘D compares with disk, and Quick Fix is ⌥↵ because ⌘. stops Claude.

⌘/ comments with the marker of the file's language, placed before the first character of the line; with several lines selected it uses their smallest indentation, and it uncomments when every line is already commented. With several cursors, the line commands (comment, move, copy, delete) act on the first cursor only. Fold regions with the arrows in the gutter; ⌥⌘] and ⌘K ⌘J unfold. **Go to line** (⌃G) takes a line or `line:column`; a number out of range keeps the dialog open and says which lines exist.

| Action | Shortcut |
| --- | --- |
| Command palette / keyboard shortcuts | ⇧⌘P or F1 / ⌘K ⌘S |
| Switch between the Agents view and the Code view | ⌘E |
| Open folder / recent projects / quick open / new file | ⌘O / ⌃R / ⌘P / ⌘N |
| Show main window | ⇧⌘N |
| New conversation | ⌥⌘N |
| Hide Tandem / hide others | ⌘H / ⌥⌘H |
| Minimize the window | ⌘M |
| Open a folder in a new window | ⌥⌘O |
| Save / save all / save copy | ⌘S / ⌥⌘S / ⇧⌘S |
| Close file (the window when no file is open) / close all / reopen closed file | ⌘W / ⌘K ⌘W / ⇧⌘T |
| Copy path / copy relative path / reveal in Finder | ⌘K P / ⇧⌥⌘C / ⌘K R |
| Find / replace / find next / find previous | ⌘F / ⌥⌘F / ⌘G / ⇧⌘G |
| Search the project | ⇧⌘F |
| Toggle line comment / block comment | ⌘/ / ⇧⌥A |
| Add / remove line comment | ⌘K ⌘C / ⌘K ⌘U |
| Move line up / down | ⌥↑ / ⌥↓ |
| Copy line up / down | ⇧⌥↑ / ⇧⌥↓ |
| Delete line | ⇧⌘K |
| Insert line below / above | ⌘↵ / ⇧⌘↵ |
| Indent / outdent line | ⌘] / ⌘[ |
| Join lines / trim trailing whitespace | ⌃J / ⌘K ⌘X |
| Add next occurrence / select all occurrences | ⌘D / ⇧⌘L |
| Add cursor above / below / at line ends | ⌥⌘↑ / ⌥⌘↓ / ⇧⌥I |
| Expand / shrink selection | ⌃⇧→ / ⌃⇧← (also with ⌘) |
| Go to line / definition / matching bracket | ⌃G / F12 / ⇧⌘\ |
| Go to symbol in workspace / implementation | ⌘T / ⌘F12 |
| Show call hierarchy | ⇧⌥H |
| Back / forward | ⌃- / ⌃⇧- |
| Next / previous tab | ⌃Tab / ⌃⇧Tab (also ⌥⌘→ / ⌥⌘←, ⇧⌘] / ⇧⌘[) |
| Go to tab 1–9 | ⌘1 – ⌘9 |
| Next / previous problem | F8 / ⇧F8 |
| Trigger suggestions | ⌃Space |
| Trigger parameter hints | ⇧⌘Space |
| Show hover (the tooltip at the caret) | ⌘K ⌘I |
| Show or hide the file explorer / show the explorer | ⌘B / ⇧⌘E |
| Show or hide the chat / focus the chat | ⌥⌘B / ⌘L |
| Show or hide the bottom panel / Terminal / Problems (Agents view: the terminal pane) | ⌘J / ⌃` / ⇧⌘M |
| Word wrap / full screen | ⌥Z / ⌃⌘F |
| Unfold / unfold all | ⌥⌘] / ⌘K ⌘J |
| Compare with disk | ⇧⌘D |
| Editor text size, for all projects | ⌘= / ⌘− |
| Format buffer / references / document symbols | ⇧⌥F / ⇧F12 / ⇧⌘O |
| Rename symbol / quick fix / organize imports | F2 / ⌥↵ / ⇧⌥O |
| Check my work | ⌥⌘C |
| Stop Claude | ⌘. |
| Allow / deny Claude’s request | ⌥⌘↩ / ⌥⌘⌫ |
| Settings | ⌘, |

## Appearance and fonts

Settings (⌘,) → **Appearance** has **Opacity** and **Background blur** under **Window**, then the **Agents view** and **Code view** layout choices. The window changes while you drag.

- **Opacity** (30–100%, 100 by default) fades the window’s backgrounds (panels, popups and the frame around them) so you can see what is behind it; text and icons stay opaque. It stops at 30% so the window cannot disappear. The traffic lights do not fade.
- **Background blur** (0–100, 50 by default) softens what shows through the window. At 0 the blur is off and what is behind the window shows sharp. If your Mac does not let Tandem set the blur strength, **Background blur** is a switch that turns the standard macOS blur on or off.
- If **Reduce transparency** is on in System Settings → Accessibility → Display, the window is opaque and has no blur, and **Appearance** says so; your opacity and blur come back when you turn it off. **Increase contrast** there makes borders and secondary text stronger. Tandem reads both at launch and each time one of its windows comes to the front.

Settings → **Fonts** starts with the **Defaults** card: a **Text** font (the system font, 13 px, ligatures on) and a **Code** font (FiraCode Nerd Font, 13 px, ligatures on). Every area of the window follows one of them: the interface (buttons, menus, panels, dialogs, the title and status bars, Settings), chat text and the file explorer follow the text font; the editor, the terminal and chat code follow the code font. Below the defaults each area has a card of its own with **Font**, **Size** and **Ligatures**, which can be set apart from its default. The first entry of each, named after what following the default gives (`Default (FiraCode Nerd Font)`, `Default (13 px)`, `Default (On)`), makes that value follow the default again; while an area has a value of its own, **Reset font, size and ligatures** under its card makes it follow its default in everything. Each font list shows every installed font and can be searched; sizes are whole pixels from 10 to 30. ⌘= and ⌘− change the editor's size. While the terminal follows a Nerd Font, it uses that font's Mono variant when it is installed, so the font's icons fit one cell. The interface size also scales the toolkit's own text and spacing (menus, tooltips, lists, dialogs). The cards over the editor (completions, signature help, the hover tooltip, rename) show code in the editor's font and their other text in the interface font; code in their documentation is one pixel smaller than the editor's text.

Ligatures draw pairs such as `->`, `!=` and `>=` as one sign in fonts that have them, such as FiraCode; the ligature settings turn the OpenType features `calt` and `liga` on or off, as VS Code does. The interface's setting does not reach the tooltips of buttons, which always use the font's own setting. A saved font that is no longer installed is replaced by Menlo for code and by the system font for text. Settings then shows a warning such as `FiraCode Nerd Font is not installed, so code uses Menlo.` under that font, and the font list shows `<font> (not installed)`.

⌘= and ⌘− change the editor's text size in every project, and the editor's **Size** menu under Fonts moves with them. When they bring it back to the code font's size, the menu shows its `Default` entry again (`Default (13 px)` with the code font at 13 px) and the editor follows the code font's size from then on. The text size a project had before is no longer used.

Fonts saved by an earlier Tandem, one per pane, are read once and kept as the areas' own settings where they differ from the new defaults. Tandem then saves the new form; an earlier Tandem that reads it ignores what it does not know and shows its own default fonts.

The appearance and the fonts are the same for every project. They are saved in the state folder with the other preferences, so they survive a restart.

## Health, recovery and rollback

Settings (⌘,) → **About** shows, under **Tandem**, the Tandem version, the helper and Node.js in use, the release id and a note on what this build is; a helper or Node.js problem shows there in red. Under **Recovery** it shows the recovery profile, with **Open recovery folder** and, in a release, **Open third-party notices**. If the bundled helper is missing or damaged, Tandem says `The bundled Claude helper is missing or damaged. Reinstall a verified Tandem release; editing still works.` Repair it by installing a verified release, not by replacing files inside the bundle.

Tandem's state lives in `~/Library/Application Support/Tandem/workspace` unless you pass `--state-dir`. It holds the database `workspace.sqlite` (open tabs, drafts, preferences and the chat tasks) and, under `takeover/`, the snapshots of takeovers whose files still wait for Keep or Undo. A snapshot is removed once each of its files is decided. One Tandem process uses a state folder at a time. Claude Code keeps its own sign-in and session history outside this folder.

The database is at **schema 6**. Opening an older profile first writes a backup next to it (`workspace-schema<N>-backup-<time>.sqlite`), then upgrades it. Tasks from the earlier Codex-based design stay in the database untouched but are not shown. A Tandem that finds a newer schema than it knows refuses to open the profile and does not change it.

To point the launcher back at the previously installed release:

```sh
python3 scripts/macos_release.py rollback
```

Quit Tandem first. Rollback changes only the launcher link, never the database. A release from before the Claude chat (schema 5) cannot open a schema-6 profile; start it with its own profile instead, for example `"$HOME/Applications/Tandem.app/Contents/MacOS/tandem" --state-dir "$HOME/Library/Application Support/Tandem/older-profile"`. Do not overwrite the current database to force a downgrade.

## Build and verify another local release

You need Rust 1.100.0, Node.js 20 or newer with npm, Xcode (packaging compiles the app icon with its `actool`; the Command Line Tools alone do not include it), and network access (npm packages and two public license texts are downloaded). Commit the source you want to package and check that `git status --short` prints nothing. Choose a new release id from the date and the short commit id; packaging never overwrites an existing release. Then, from the repository root:

```sh
RELEASE=claude-companion-YYYYMMDD-SHORTHEAD   # for example claude-companion-20261116-1a2b3c4
(cd crates/tandem-claude/helper && npm ci && npm test)
python3 -m unittest discover -s scripts/tests
~/.cargo/bin/cargo test --workspace
~/.cargo/bin/cargo clippy --workspace --all-targets -- -D warnings
~/.cargo/bin/cargo fmt --check
~/.cargo/bin/cargo build --release -p tandem
python3 scripts/prepare-notices.py
python3 scripts/collect-notices.py --output ".tandem-local/notices/$RELEASE"
python3 scripts/macos_release.py package --release-id "$RELEASE" --notices ".tandem-local/notices/$RELEASE"
python3 scripts/macos_release.py verify "$PWD/.tandem-local/releases/$RELEASE/Tandem.app"
".tandem-local/releases/$RELEASE/Tandem.app/Contents/MacOS/tandem" --runtime-status
```

- `npm ci` installs exactly the helper packages in `package-lock.json`, including the Claude Agent SDK and its Claude Code binary.
- `prepare-notices.py` downloads the pinned MIT and Apache-2.0 license texts, writes Tandem's cargo metadata, and checks that the installed helper matches the pins in `scripts/release-inputs.json` (Claude Agent SDK version and Claude Code binary fingerprint). Its private working folder is `.tandem-local/m5`, a name kept from an earlier milestone.
- To update the Claude Agent SDK, change its exact version in `crates/tandem-claude/helper/package.json`, run `npm install` there, and set `claude_agent_sdk_version`, `claude_code_version` (the SDK package's `claudeCodeVersion`) and `claude_code_binary_sha256` (`shasum -a 256 node_modules/@anthropic-ai/claude-agent-sdk-darwin-arm64/claude` in the helper folder) in `scripts/release-inputs.json`. Add the fingerprint it replaces to `earlier_claude_code_binary_sha256`, so installed releases built with the old SDK can still be verified, installed over and rolled back to.
- `collect-notices.py` gathers the notices of Tandem's cargo dependencies and of the helper's npm packages, and must end with `0 unresolved notices`. See [third-party-notices.md](third-party-notices.md).
- `package` refuses notices collected from a different `Cargo.lock` or helper lockfile, unresolved notices, a helper that does not match its pins, and an existing release id. It compiles the app icon, `crates/tandem/resources/Tandem.icon`, into `Assets.car` and a `Tandem.icns` fallback, and writes `.tandem-local/releases/<release-id>/Tandem.app`, signed ad hoc.
- `--runtime-status` should print `Claude helper bundled · …/Contents/Resources/claude-helper/main.mjs · Node <version> · <path>`.

Keep the bundle, its inventory and your test notes private under `.tandem-local/`. Verification checks the files and the signature; it does not prove that the app works well, and the build is not notarized. Installing is the separate `install` command shown at the top.

### Development bundle

For a quick app bundle of a debug build, with the helper but without notices:

```sh
(cd crates/tandem-claude/helper && npm ci)
~/.cargo/bin/cargo build -p tandem
python3 scripts/package-macos-dev.py
```

It prints the path of `.tandem-local/m5/Tandem.app`, an app named **Tandem M5** after an earlier milestone, with its own bundle identifier. It has no notices folder, so Settings shows no **Open third-party notices** button.

## Check the UI offline

`chat_ui_seed` writes a small Rust project with ten tasks, a second project and a conversation whose folder is missing, all in a new state folder. So the chat panel and the Agents view can be checked by hand without Claude and without using your subscription:

- `Add a --json flag to the CLI`: a conversation and a plan card in the Plan phase. Its first message shows two attachment chips, `Cargo.toml` and `src/cli.rs`, and `/` in its message box shows `Commands load when Claude connects.`, because offline no session opens;
- `Add a --json flag to the CLI (guided)`, selected at start: a guided build at step 1 of 4 with stored guidance at all three help levels (the Beginner one inserts after a line);
- `Add a --json flag to the CLI (Claude did step 1)`: a takeover's three changed files waiting for Keep or Undo;
- `Reword the name help text (update a line)`: Beginner guidance that replaces one line, for checking the selection **Open file** makes;
- `Run the tests (a command step)`: Beginner guidance for a command, for checking explanations on a command;
- `Add a --json flag to the CLI (all steps finished)`: every step done, with the `All steps are finished` card and its **Check again** and **Fix it for me**;
- `Add a --json flag to the CLI (done)`: a finished task with its **Task complete** card (`4 steps · 3 files changed`; the seed project is not a git repository, so there is no **Commit**);
- `Rename the binary`, `Add a --version flag` and `Explain the clap derive`: short conversations, so the project has more than eight and the Agents view lists the newest eight, the selected guided build after them, and **Show all (10)**; `Explain the clap derive` also has a subagent's call with the two calls it made, for checking **View** and the read-only subagent view;
- `Add a README` in the second project, `project-b`: a conversation where Claude builds;
- `Fix the build on Linux` in `missing`, a folder that the seed never creates: the Agents view lists the project with `Folder not found`, and its Code view shows `Can’t find <path>. It may have been moved or deleted.` with an **Open folder…** button.

```sh
~/.cargo/bin/cargo build -p tandem
~/.cargo/bin/cargo run -p tandem --example chat_ui_seed -- /tmp/tandem-ui-check
```

The folder argument is optional (by default the seed creates a new folder in the system's temporary folder) and must not exist yet. The seed prints the project and state paths and the launch command, `TANDEM_CLAUDE_OFFLINE=1 target/debug/tandem <project> --state-dir <state>`; run that from the repository root. Because of the folder argument, the seed project opens in a window of its own, in the Code view; ⌘E shows its Agents view, which lists only that project. ⇧⌘N opens the main window, which lists all three projects and marks the seed project as open in its own window. With `TANDEM_CLAUDE_OFFLINE=1`, Tandem never starts the helper: the chat says `Claude is unavailable`, the buttons that need Claude are disabled, and Keep and Undo still work. The development bundle's `.tandem-local/m5/Tandem.app/Contents/MacOS/tandem` takes the same arguments.

`tool_calls_seed` writes the same small project with one conversation, `Every kind of tool call`. It holds a finished call of each tool the chat has an icon for, two MCP calls, a subagent (`Agent`) with three calls under it (click its line to show them), a tool Tandem does not know, a failed command and a call saved before calls had details. Run it like `chat_ui_seed` and launch Tandem with the command it prints:

```sh
~/.cargo/bin/cargo run -p tandem --example tool_calls_seed -- /tmp/tandem-tool-calls
```

`long_chat_seed` writes the same small project with one very long conversation, `A runaway wait loop`: 5,000 different commands, a subagent (`Agent`) that ran the same search 2,000 times and read 300 files, then the same blocked `sleep 55` command 50,000 times in a row. It is for checking that the chat stays quick with tens of thousands of tool calls. Writing it takes up to a few minutes. Run it like `chat_ui_seed` and launch Tandem with the command it prints:

```sh
~/.cargo/bin/cargo run -p tandem --example long_chat_seed -- /tmp/tandem-long-chat
```

**Background work without Claude.** The helper's test mock plays a few scenarios in place of Claude Code, so the working line, the work panel, shells and live subagents can be checked by hand. It uses only the mock and never your subscription. After `npm ci` in `crates/tandem-claude/helper` and the seed above, make a helper folder that loads the mock, then launch the seed project with it, from the repository root:

```sh
mkdir -p /tmp/tandem-mock-helper
ln -s "$PWD/crates/tandem-claude/helper/node_modules" /tmp/tandem-mock-helper/node_modules
printf '%s\n' \
  "process.argv.push('--sdk=$PWD/crates/tandem-claude/helper/test/support/mock-sdk.mjs');" \
  "await import('$PWD/crates/tandem-claude/helper/main.mjs');" > /tmp/tandem-mock-helper/main.mjs
TANDEM_CLAUDE_HELPER_DIR=/tmp/tandem-mock-helper target/debug/tandem <project> --state-dir <state>
```

Leave out `TANDEM_CLAUDE_OFFLINE`, so the chat connects to the mock. Start a **New conversation** and send one of these messages; the mock plays the scenario the whole message names. In a seeded conversation such as `Rename the binary`, the first message carries a recap of the conversation, so the mock plays a scenario only from the second message on.

- `hold`: a turn that runs until you stop it, with the working line and the stop button;
- `jobs`: a subagent that searches and finishes, then a workflow, a background shell and a background subagent that go on after the reply, in the work panel;
- `workflow`: a workflow that Claude starts from a script, in two phases, which goes on after the reply: two agents run and one waits, then one finishes, one fails and the last one starts, then the workflow ends and leaves the panel. Put `MOCK_STEP_MS=3000` before `TANDEM_CLAUDE_HELPER_DIR=…` in the launch command to space its steps 3 seconds apart; without it they come at once;
- `ask`: a permission card, with the waiting dot in the Agents view;
- `question`: Claude's questions in the dialog, a single choice with HTML previews and then a multiple choice; the reply lists the answers;
- `question_cancel`: questions that Claude Code withdraws at once, so no dialog stays;
- `unprompted`: a reply, then a turn Claude Code starts by itself, which runs until you stop it.
