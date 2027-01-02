//! Messages that a shell prints itself, whichever harness started it.
use crate::session::Key;
use sha2::{Digest, Sha256};

/// Lets a reader skip output without it before decoding the output.
pub(crate) const MESSAGE: &str = "command not found";

/// The command a shell could not find, if the whole line is its message:
/// `zsh:1: command not found: name` or `bash: line 1: name: command not found`.
/// Anything else before the message, such as the file and line of a search result,
/// means that the line only quotes it.
fn missing(line: &str) -> Option<&str> {
    let line = line.trim_end();
    let (source, name) = line.split_once(": command not found: ").or_else(|| {
        line.strip_suffix(MESSAGE)?
            .strip_suffix(": ")?
            .rsplit_once(": ")
    })?;
    let source = source
        .rsplit_once(": line ")
        .or_else(|| source.rsplit_once(':'))
        .filter(|(_, line)| line.parse::<u32>().is_ok())
        .map_or(source, |(source, _)| source);
    let word = |text: &str| !text.is_empty() && !text.contains(char::is_whitespace);
    (word(source) && !source.contains(':') && word(name)).then_some(name)
}

/// Digests of the commands a shell reported as missing in this output, each once.
pub(crate) fn missing_commands(output: &str) -> Vec<Key> {
    let mut found = Vec::new();
    if output.contains(MESSAGE) {
        for name in output.lines().filter_map(missing) {
            let key = Sha256::digest(name).into();
            if !found.contains(&key) {
                found.push(key);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::missing;

    #[test]
    fn only_a_whole_message_of_a_shell_names_a_missing_command() {
        for line in [
            "zsh: command not found: tool",
            "zsh:1: command not found: tool",
            "(eval):12: command not found: tool\r",
            "wrapper:1: command not found: tool",
            "bash: tool: command not found",
            "bash: line 3: tool: command not found",
            "/tmp/run.sh: line 3: tool: command not found",
        ] {
            assert_eq!(missing(line), Some("tool"), "{line}");
        }
        for line in [
            "command not found",
            "command not found: tool",
            "tool: command not found",
            "notes.md:12:zsh:1: command not found: tool",
            "notes.md:12:bash: tool: command not found",
            "It failed with zsh: command not found: tool",
            "zsh: command not found: tool, so install it",
            "zsh: command not found: ",
        ] {
            assert_eq!(missing(line), None, "{line}");
        }
    }
}
