use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_min_discount")]
    pub min_discount: i32,
    #[serde(default = "default_country")]
    pub country: String,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_true")]
    pub notify: bool,
    #[serde(default)]
    pub apps: Vec<AppCfg>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppCfg {
    pub appid: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub target_price: Option<f64>,
    #[serde(default)]
    pub min_discount: Option<i32>,
}

fn default_min_discount() -> i32 {
    50
}
fn default_country() -> String {
    "CN".to_string()
}
fn default_language() -> String {
    "english".to_string()
}
fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Config {
            min_discount: default_min_discount(),
            country: default_country(),
            language: default_language(),
            notify: true,
            apps: Vec::new(),
        }
    }
}

impl Config {
    pub fn dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("steam-watch")
    }

    pub fn path() -> PathBuf {
        Self::dir().join("config.toml")
    }

    pub fn log_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("steam-watch")
            .join("logs")
    }

    pub fn state_path() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("steam-watch")
            .join("state.json")
    }

    pub fn load() -> Result<Self> {
        let p = Self::path();
        if !p.exists() {
            return Ok(Config::default());
        }
        let s = std::fs::read_to_string(&p)
            .with_context(|| format!("failed to read config: {}", p.display()))?;
        toml::from_str(&s).with_context(|| format!("failed to parse config: {}", p.display()))
    }

    pub fn save(&self) -> Result<()> {
        let p = Self::path();
        let s = toml::to_string_pretty(self)?;
        write_atomic(&p, s.as_bytes())
    }

    pub fn find(&self, appid: u64) -> Option<&AppCfg> {
        self.apps.iter().find(|a| a.appid == appid)
    }

    pub fn find_mut(&mut self, appid: u64) -> Option<&mut AppCfg> {
        self.apps.iter_mut().find(|a| a.appid == appid)
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.tmp",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("f")
    ));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_threshold_is_50() {
        assert_eq!(Config::default().min_discount, 50);
    }

    #[test]
    fn roundtrip_toml() {
        let mut c = Config::default();
        c.apps.push(AppCfg {
            appid: 2001120,
            name: "Split Fiction".into(),
            target_price: Some(9.99),
            min_discount: None,
        });
        let s = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&s).unwrap();
        assert_eq!(back.apps[0].appid, 2001120);
        assert_eq!(back.apps[0].target_price, Some(9.99));
        assert_eq!(back.apps[0].name, "Split Fiction");
    }
}
