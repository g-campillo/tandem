//! What Tandem says when it cannot start: on stderr always, and in a native alert when
//! it was not started from a terminal (from Finder or the Dock), where stderr is unseen.

use std::io::IsTerminal as _;

/// The step of the launch that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchStep {
    /// The command line or the environment (HOME).
    Arguments,
    /// The folder given on the command line.
    OpenProject,
    /// Tandem's saved state (`--state-dir`).
    OpenState,
    /// The first window.
    OpenWindow,
}

/// Pure: the alert's title and message for `step` failing with `error` (its whole
/// chain, as `{error:#}` prints it).
pub fn launch_failure_text(step: LaunchStep, error: &str) -> (String, String) {
    // The message adds its own full stop after the cause.
    let cause = error.trim_end().trim_end_matches('.');
    let (title, next_step) = match step {
        LaunchStep::Arguments => (
            "Tandem couldn’t start",
            "Run “tandem --help” in Terminal to see the options.",
        ),
        LaunchStep::OpenProject => (
            "Tandem couldn’t open the folder",
            "Check that the folder exists and that you can read it, then open Tandem again.",
        ),
        LaunchStep::OpenState => (
            "Tandem couldn’t open its saved state",
            "Check that the folder is on a disk you can write to, or start Tandem with \
             --state-dir and another folder.",
        ),
        LaunchStep::OpenWindow => (
            "Tandem couldn’t open a window",
            "Quit Tandem and open it again.",
        ),
    };
    (title.to_owned(), format!("{cause}. {next_step}"))
}

/// Pure: `text` as an AppleScript string literal.
pub fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Prints the failure, shows the alert when stderr is not a terminal, and exits with 1.
pub fn fail(step: LaunchStep, error: &anyhow::Error) -> ! {
    let (title, message) = launch_failure_text(step, &format!("{error:#}"));
    eprintln!("{title}: {error:#}");
    if !std::io::stderr().is_terminal() {
        // Best effort: stderr already holds the failure, so a failure to run the alert
        // changes nothing.
        let _ = std::process::Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg(format!(
                "display alert {} message {} as critical",
                applescript_string(&title),
                applescript_string(&message)
            ))
            .status();
    }
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::{LaunchStep, applescript_string, launch_failure_text};
    use std::collections::HashSet;

    #[test]
    fn launch_failure_names_the_cause_and_the_next_step() {
        let error = "No such file or directory (os error 2)";
        let (title, message) = launch_failure_text(LaunchStep::OpenProject, error);
        assert_eq!(title, "Tandem couldn’t open the folder");
        assert!(message.starts_with(error), "{message}");
        assert!(message.ends_with("then open Tandem again."), "{message}");

        let steps = [
            LaunchStep::Arguments,
            LaunchStep::OpenProject,
            LaunchStep::OpenState,
            LaunchStep::OpenWindow,
        ];
        let titles: HashSet<String> = steps
            .iter()
            .map(|step| launch_failure_text(*step, error).0)
            .collect();
        assert_eq!(titles.len(), steps.len(), "{titles:?}");
    }

    #[test]
    fn applescript_strings_escape_quotes_and_backslashes() {
        assert_eq!(
            applescript_string(r#"say "hi" \ bye"#),
            r#""say \"hi\" \\ bye""#
        );
    }
}
