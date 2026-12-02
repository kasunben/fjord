//! Plain-language prompts, used only when a person is at the terminal.

use std::io::{self, BufRead, IsTerminal, Write};

/// Whether prompts may be shown: not `--yes`, and both standard input and
/// standard error are terminals.
pub fn interactive(yes: bool) -> bool {
    !yes && io::stdin().is_terminal() && io::stderr().is_terminal()
}

/// Ask a question with a default answer. An empty reply keeps the default.
pub fn ask(question: &str, default: &str) -> io::Result<String> {
    let mut stderr = io::stderr();
    write!(stderr, "{question} [{default}]: ")?;
    stderr.flush()?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    let answer = line.trim();
    Ok(if answer.is_empty() {
        default.to_string()
    } else {
        answer.to_string()
    })
}
