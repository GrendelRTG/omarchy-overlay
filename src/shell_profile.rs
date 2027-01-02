//! The block Omarchy Overlay adds to a PowerShell profile: one guarded line that dot-sources
//! its shell setup, between markers so Remove can take exactly that block out again.

pub const START: &str = "# >>> Omarchy Overlay shell >>>";
pub const END: &str = "# <<< Omarchy Overlay shell <<<";

/// The profile line: runs the setup only while the file exists, so nothing breaks if the
/// overlay's folder is deleted without Remove.
pub fn hook(script: &str) -> String {
    let quoted = script.replace('\'', "''");
    format!("if (Test-Path -LiteralPath '{quoted}') {{ . '{quoted}' }}")
}

/// True when the profile already holds the block.
pub fn has_block(profile: &str) -> bool {
    profile.lines().any(|line| line.trim() == START)
}

/// The profile with the block in place: replaced where it was, else appended.
pub fn with_block(profile: &str, script: &str) -> String {
    let block = format!("{START}\r\n{}\r\n{END}\r\n", hook(script));
    let rest = without_block(profile);
    if rest.is_empty() {
        return block;
    }
    let separator = if rest.ends_with('\n') { "" } else { "\r\n" };
    format!("{rest}{separator}{block}")
}

/// The profile without the block; everything else is kept as it was.
pub fn without_block(profile: &str) -> String {
    let mut out = String::with_capacity(profile.len());
    let mut inside = false;
    for line in profile.split_inclusive('\n') {
        let trimmed = line.trim();
        if !inside && trimmed == START {
            inside = true;
        } else if inside && trimmed == END {
            inside = false;
        } else if !inside {
            out.push_str(line);
        }
    }
    // An unclosed block would swallow the user's lines after it: keep the text as it was.
    if inside {
        return profile.to_string();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = r"C:\Users\o'neil\shell\omarchy.ps1";

    #[test]
    fn adds_to_an_empty_profile_and_removes_to_empty() {
        let text = with_block("", SCRIPT);
        assert!(has_block(&text));
        assert!(text.contains("Test-Path -LiteralPath 'C:\\Users\\o''neil\\shell\\omarchy.ps1'"));
        assert_eq!(without_block(&text), "");
    }

    #[test]
    fn keeps_the_users_lines_and_replaces_rather_than_duplicates() {
        let user = "Set-Alias vim nvim\r\n$x = 1";
        let once = with_block(user, SCRIPT);
        let twice = with_block(&once, r"D:\other\omarchy.ps1");
        assert_eq!(twice.matches(START).count(), 1);
        assert!(twice.contains(r"D:\other") && !twice.contains("o''neil"));
        assert_eq!(without_block(&twice), "Set-Alias vim nvim\r\n$x = 1\r\n");
        assert!(twice.starts_with(user));
    }

    #[test]
    fn leaves_an_unclosed_block_alone() {
        let broken = format!("{START}\nmine\n");
        assert_eq!(without_block(&broken), broken);
    }
}
