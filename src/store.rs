use crate::config::{write_atomic, Config};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const HISTORY_CAP: usize = 730;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub last_run: Option<String>,
    #[serde(default)]
    pub apps: HashMap<String, AppState>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct AppState {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub lowest: Option<i64>,
    #[serde(default)]
    pub last_alert: Option<Alert>,
    #[serde(default)]
    pub history: Vec<Point>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    pub final_cents: i64,
    pub discount_end: Option<i64>,
    pub ts: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Point {
    pub ts: String,
    pub final_cents: Option<i64>,
    pub orig_cents: Option<i64>,
    pub pct: i32,
    #[serde(default)]
    pub ends: Option<i64>,
}

impl State {
    pub fn load() -> Result<Self> {
        let p = Config::state_path();
        if !p.exists() {
            return Ok(State::default());
        }
        let s = std::fs::read_to_string(&p)
            .with_context(|| format!("failed to read state: {}", p.display()))?;
        Ok(serde_json::from_str(&s).unwrap_or_default())
    }

    pub fn save(&self) -> Result<()> {
        let p = Config::state_path();
        let s = serde_json::to_string_pretty(self)?;
        write_atomic(&p, s.as_bytes())
    }

    pub fn app(&self, appid: u64) -> Option<&AppState> {
        self.apps.get(&appid.to_string())
    }

    pub fn app_mut(&mut self, appid: u64) -> &mut AppState {
        self.apps.entry(appid.to_string()).or_default()
    }

    pub fn record(&mut self, appid: u64, name: &str, p: &Point) {
        let st = self.app_mut(appid);
        if !name.is_empty() {
            st.name = name.to_string();
        }
        if let Some(f) = p.final_cents {
            if f > 0 {
                st.lowest = Some(match st.lowest {
                    Some(l) => l.min(f),
                    None => f,
                });
            }
        }
        st.history.push(p.clone());
        if st.history.len() > HISTORY_CAP {
            let drop = st.history.len() - HISTORY_CAP;
            st.history.drain(0..drop);
        }
    }

    pub fn already_alerted(&self, appid: u64, final_cents: i64, end: Option<i64>) -> bool {
        match self.app(appid).and_then(|s| s.last_alert.as_ref()) {
            Some(a) => a.final_cents == final_cents && a.discount_end == end,
            None => false,
        }
    }

    pub fn mark_alerted(&mut self, appid: u64, final_cents: i64, end: Option<i64>, ts: &str) {
        self.app_mut(appid).last_alert = Some(Alert {
            final_cents,
            discount_end: end,
            ts: ts.to_string(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(f: i64, pct: i32) -> Point {
        Point {
            ts: "2026-12-14T21:00:00+08:00".into(),
            final_cents: Some(f),
            orig_cents: Some(19800),
            pct,
            ends: None,
        }
    }

    #[test]
    fn lowest_tracks_minimum() {
        let mut s = State::default();
        s.record(1, "x", &pt(19800, 0));
        assert_eq!(s.app(1).unwrap().lowest, Some(19800));
        s.record(1, "x", &pt(9900, 50));
        assert_eq!(s.app(1).unwrap().lowest, Some(9900));
        s.record(1, "x", &pt(15000, 24));
        assert_eq!(s.app(1).unwrap().lowest, Some(9900));
    }

    #[test]
    fn zero_price_not_recorded_as_lowest() {
        let mut s = State::default();
        s.record(1, "x", &pt(0, 100));
        assert_eq!(s.app(1).unwrap().lowest, None);
    }

    #[test]
    fn alert_dedup_same_price_same_end() {
        let mut s = State::default();
        assert!(!s.already_alerted(1, 9900, Some(123)));
        s.mark_alerted(1, 9900, Some(123), "t1");
        assert!(s.already_alerted(1, 9900, Some(123)));
        assert!(!s.already_alerted(1, 8900, Some(123)));
        assert!(!s.already_alerted(1, 9900, Some(456)));
    }

    #[test]
    fn history_capped() {
        let mut s = State::default();
        for i in 0..(HISTORY_CAP + 10) {
            s.record(1, "x", &pt(1000 + i as i64, 0));
        }
        assert_eq!(s.app(1).unwrap().history.len(), HISTORY_CAP);
        assert_eq!(
            s.app(1).unwrap().history.last().unwrap().final_cents,
            Some(1000 + (HISTORY_CAP + 9) as i64)
        );
    }

    #[test]
    fn roundtrip_json() {
        let mut s = State::default();
        s.record(2001120, "Split Fiction", &pt(19800, 0));
        s.mark_alerted(2001120, 9900, Some(1797530400), "2026-12-18T21:00:00+08:00");
        let js = serde_json::to_string(&s).unwrap();
        let back: State = serde_json::from_str(&js).unwrap();
        assert_eq!(back.app(2001120).unwrap().name, "Split Fiction");
        assert_eq!(back.app(2001120).unwrap().lowest, Some(19800));
        assert!(back.already_alerted(2001120, 9900, Some(1797530400)));
    }

    #[test]
    fn corrupted_state_falls_back_to_empty() {
        let parsed: Result<State, _> = serde_json::from_str("{ this is not json");
        assert!(parsed.is_err());
    }
}
