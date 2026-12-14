use crate::config::Config;
use anyhow::Result;
use std::fs::OpenOptions;
use std::io::Write;

pub struct Logger {
    path: std::path::PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Alert,
    Warn,
    Error,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Info => "INFO",
            Level::Alert => "ALERT",
            Level::Warn => "WARN",
            Level::Error => "ERROR",
        }
    }
}

impl Logger {
    pub fn open() -> Result<Self> {
        let dir = Config::log_dir();
        std::fs::create_dir_all(&dir)?;
        Ok(Logger {
            path: dir.join("check.log"),
        })
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &self,
        level: Level,
        appid: u64,
        name: &str,
        final_display: &str,
        orig_display: &str,
        pct: i32,
        days_left: Option<i64>,
        note: &str,
    ) -> Result<()> {
        let remain = match days_left {
            Some(d) => format!("{d}d left"),
            None => "-".to_string(),
        };
        self.append(&format!(
            "{}\t{}\t{}\t{}\t{}\t<- {}\t{}%\t{}\t{}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            level.as_str(),
            appid,
            name,
            final_display,
            orig_display,
            pct,
            remain,
            note
        ))
    }

    pub fn event(&self, level: Level, msg: &str) -> Result<()> {
        self.append(&format!(
            "{}\t{}\t-\t-\t-\t-\t-\t-\t{}\n",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            level.as_str(),
            msg
        ))
    }

    fn append(&self, line: &str) -> Result<()> {
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        f.write_all(line.as_bytes())?;
        f.flush()?;
        Ok(())
    }

    pub fn tail(&self, n: usize) -> Result<Vec<String>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let s = std::fs::read_to_string(&self.path)?;
        let mut lines: Vec<&str> = s.lines().collect();
        if lines.len() > n {
            lines = lines.split_off(lines.len() - n);
        }
        Ok(lines.into_iter().map(|s| s.to_string()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn level_strings() {
        assert_eq!(Level::Info.as_str(), "INFO");
        assert_eq!(Level::Alert.as_str(), "ALERT");
        assert_eq!(Level::Error.as_str(), "ERROR");
    }
}
