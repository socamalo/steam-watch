use anyhow::{Context, Result};
use std::process::Command;

pub fn notify(title: &str, body: &str) -> Result<()> {
    let script = format!(
        "display notification \"{}\" with title \"{}\" sound name \"Glass\"",
        escape(&super::flatten(body)),
        escape(&super::flatten(title))
    );
    let out = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
        .context("failed to launch osascript")?;
    if out.status.success() {
        Ok(())
    } else {
        anyhow::bail!(
            "osascript failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_quotes() {
        assert_eq!(escape(r#"a"b\c"#), r#"a\"b\\c"#);
    }
}
