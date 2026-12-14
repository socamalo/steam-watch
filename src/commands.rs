use crate::config::{AppCfg, Config};
use crate::judge::{judge, Verdict};
use crate::logfile::{Level, Logger};
use crate::notify;
use crate::schedule;
use crate::steam::{extract_appid, Client, PriceInfo};
use crate::store::{Point, State};
use anyhow::{anyhow, Result};
use chrono::Local;
use std::collections::HashMap;

pub fn cmd_add(
    input: &str,
    target: Option<f64>,
    min_discount: Option<i32>,
    name: Option<String>,
) -> Result<()> {
    let appid =
        extract_appid(input).ok_or_else(|| anyhow!("cannot parse an appid from '{input}'"))?;
    let mut cfg = Config::load()?;

    if let Some(existing) = cfg.find_mut(appid) {
        if let Some(t) = target {
            existing.target_price = Some(t);
        }
        if let Some(m) = min_discount {
            existing.min_discount = Some(m);
        }
        if let Some(n) = name {
            existing.name = n;
        }
        let desc = describe_cfg(existing);
        cfg.save()?;
        println!("Updated {appid}: {desc}");
        return Ok(());
    }

    let client = Client::new(&cfg.country, &cfg.language);
    let fetched_name = match client.fetch_appdetails(appid) {
        Ok(p) if !p.name.is_empty() => Some(p.name),
        _ => None,
    };
    let final_name = name
        .or(fetched_name)
        .unwrap_or_else(|| format!("appid {appid}"));

    let app = AppCfg {
        appid,
        name: final_name.clone(),
        target_price: target,
        min_discount,
    };
    println!("Added {appid}: {}", describe_cfg(&app));
    cfg.apps.push(app);
    cfg.save()?;
    Ok(())
}

fn describe_cfg(a: &AppCfg) -> String {
    let mut parts = vec![a.name.clone()];
    if let Some(t) = a.target_price {
        parts.push(format!("target {t:.2}"));
    }
    if let Some(m) = a.min_discount {
        parts.push(format!("threshold {m}%"));
    }
    parts.join(", ")
}

pub fn cmd_remove(appid: u64, purge: bool) -> Result<()> {
    let mut cfg = Config::load()?;
    let watched = cfg.find(appid).is_some();
    cfg.apps.retain(|a| a.appid != appid);
    if watched {
        cfg.save()?;
    }

    let mut history_cleared = false;
    if purge {
        let mut state = State::load()?;
        if state.apps.remove(&appid.to_string()).is_some() {
            state.save()?;
            history_cleared = true;
        }
    }

    match (watched, history_cleared) {
        (true, _) => println!("Removed {appid}."),
        (false, true) => println!("Cleared history for {appid}."),
        (false, false) => println!("{appid} is not being watched and has no history."),
    }
    if watched && !purge {
        println!("History is kept. Use `remove {appid} --purge` to delete it.");
    }
    Ok(())
}

pub fn cmd_list(check: bool) -> Result<()> {
    let cfg = Config::load()?;
    if cfg.apps.is_empty() {
        println!("Nothing is being watched. Add one:");
        println!("  steam-watch add https://store.steampowered.com/app/2001120/");
        return Ok(());
    }
    let state = State::load()?;

    let batch: HashMap<u64, PriceInfo> = if check {
        let client = Client::new(&cfg.country, &cfg.language);
        let ids: Vec<u64> = cfg.apps.iter().map(|a| a.appid).collect();
        client.fetch_batch(&ids).unwrap_or_default()
    } else {
        HashMap::new()
    };

    let last_check = if check {
        Some("live".to_string())
    } else {
        state
            .apps
            .values()
            .filter_map(|s| s.history.last().map(|p| p.ts.clone()))
            .max()
            .map(|ts| ts[..16.min(ts.len())].replace('T', " "))
    };

    match last_check {
        Some(ts) => println!("Watching {} game(s) · last check {ts}\n", cfg.apps.len()),
        None => println!("Watching {} game(s)\n", cfg.apps.len()),
    }

    println!(
        "{:<26} {:>10} {:>10} {:>6}  {:<8}",
        "Game", "Now", "Lowest", "Off", "Until"
    );
    for app in &cfg.apps {
        let (final_cents, pct, ends) = if check {
            match batch.get(&app.appid) {
                Some(p) => (p.final_cents, p.discount_pct, p.discount_end),
                None => (None, 0, None),
            }
        } else {
            match state.app(app.appid).and_then(|s| s.history.last()) {
                Some(p) => (p.final_cents, p.pct, p.ends),
                None => (None, 0, None),
            }
        };

        let lowest = state.app(app.appid).and_then(|s| s.lowest);
        let name = truncate(&app.name, 25);
        let now = final_cents.map(yuan).unwrap_or_else(|| "-".into());
        let low = lowest.map(yuan).unwrap_or_else(|| "-".into());
        let off = if pct > 0 {
            format!("-{pct}%")
        } else {
            "-".into()
        };
        let until = ends_label(ends);
        println!("{name:<26} {now:>10} {low:>10} {off:>6}  {until:<8}");
    }
    Ok(())
}

fn ends_label(ends: Option<i64>) -> String {
    let Some(e) = ends else {
        return "-".into();
    };
    if e <= Local::now().timestamp() {
        return "-".into();
    }
    chrono::DateTime::from_timestamp(e, 0)
        .map(|d| d.with_timezone(&Local).format("%m-%d").to_string())
        .unwrap_or_else(|| "-".into())
}

fn truncate(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max {
        s.to_string()
    } else {
        let mut out: String = chars[..max.saturating_sub(1)].iter().collect();
        out.push('…');
        out
    }
}

fn yuan(cents: i64) -> String {
    format!("¥{:.2}", cents as f64 / 100.0)
}

pub fn cmd_check(dry_run: bool, verify: bool, auto: bool) -> Result<()> {
    let cfg = Config::load()?;
    if cfg.apps.is_empty() {
        if !auto {
            println!("Nothing is being watched. Use `add` first.");
        }
        return Ok(());
    }

    let mut state = State::load()?;
    let logger = if dry_run { None } else { Some(Logger::open()?) };
    let now = Local::now();
    let now_unix = now.timestamp();
    let now_iso = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();

    if let Some(l) = &logger {
        l.event(
            Level::Info,
            &format!("check started, {} game(s)", cfg.apps.len()),
        )?;
    }

    let client = Client::new(&cfg.country, &cfg.language);
    let ids: Vec<u64> = cfg.apps.iter().map(|a| a.appid).collect();
    let batch = client.fetch_batch(&ids).unwrap_or_else(|e| {
        if let Some(l) = &logger {
            let _ = l.event(Level::Error, &format!("batch request failed: {e}"));
        }
        HashMap::new()
    });

    if !auto {
        println!(
            "Checking {} game(s) · {}",
            cfg.apps.len(),
            now.format("%Y-%m-%d %H:%M:%S")
        );
    }

    let mut alerts: Vec<String> = Vec::new();
    let mut hits = 0usize;
    let mut resolved = 0usize;

    for app in &cfg.apps {
        let mut info = batch.get(&app.appid).cloned();
        if info.is_none() {
            info = client.fetch_appdetails(app.appid).ok();
        }
        if info.is_none() {
            info = client.fetch_html(app.appid).ok();
        }

        let info = match info {
            Some(i) => i,
            None => {
                if let Some(l) = &logger {
                    l.record(
                        Level::Error,
                        app.appid,
                        &app.name,
                        "-",
                        "-",
                        0,
                        None,
                        "all sources failed, state not updated",
                    )?;
                }
                if !auto {
                    println!("  {:<10} {}  price unavailable", app.appid, app.name);
                }
                continue;
            }
        };
        resolved += 1;

        if verify {
            verify_sources(&client, &info, app.appid, auto);
        }

        let decision = judge(&info, app, cfg.min_discount);
        let days_left = info.days_left(now_unix);

        if let Some(l) = &logger {
            let level = if decision.verdict == Verdict::Hit {
                Level::Alert
            } else {
                Level::Info
            };
            l.record(
                level,
                app.appid,
                &info.name,
                &info.final_display(),
                &info.orig_display(),
                info.discount_pct,
                days_left,
                &decision.reason,
            )?;
        }

        if !dry_run && info.final_cents.is_some() {
            state.record(
                app.appid,
                &info.name,
                &Point {
                    ts: now_iso.clone(),
                    final_cents: info.final_cents,
                    orig_cents: info.orig_cents,
                    pct: info.discount_pct,
                    ends: info.discount_end,
                },
            );
        }

        if !auto {
            let remain = match days_left {
                Some(d) if info.discount_pct > 0 => format!("{d}d left"),
                _ => "-".to_string(),
            };
            println!(
                "  {:<10} {:<16} {} <- {}  {}%  {:<8} {}",
                app.appid,
                info.name,
                info.final_display(),
                info.orig_display(),
                info.discount_pct,
                remain,
                decision.reason
            );
        }

        if decision.verdict.should_notify() {
            hits += 1;
            let final_cents = info.final_cents.unwrap_or(0);
            if !state.already_alerted(app.appid, final_cents, info.discount_end) {
                let body = format!(
                    "{} {} (was {}), {}",
                    info.name,
                    info.final_display(),
                    info.orig_display(),
                    match days_left {
                        Some(d) => format!("{d} day(s) left"),
                        None => "limited time".to_string(),
                    }
                );
                alerts.push(body);
                if !dry_run {
                    state.mark_alerted(app.appid, final_cents, info.discount_end, &now_iso);
                }
            }
        }
    }

    if !dry_run {
        state.last_run = Some(now_iso.clone());
        state.save()?;
    }

    if !alerts.is_empty() {
        let body = alerts.join("\n");
        let title = if alerts.len() == 1 {
            "Steam price drop"
        } else {
            "Steam price drops"
        };
        if dry_run || !cfg.notify {
            if !auto {
                println!("\n[notification suppressed]");
                for a in &alerts {
                    println!("  {a}");
                }
            }
        } else {
            match notify::send(title, &body) {
                Ok(()) => {
                    if let Some(l) = &logger {
                        l.event(
                            Level::Alert,
                            &format!("notification sent, {} item(s)", alerts.len()),
                        )?;
                    }
                }
                Err(e) => {
                    if let Some(l) = &logger {
                        l.event(Level::Warn, &format!("notification failed: {e}"))?;
                    }
                    eprintln!("notification failed: {e}");
                    for a in &alerts {
                        eprintln!("  {a}");
                    }
                }
            }
        }
    }

    if !dry_run {
        if let Some(l) = &logger {
            l.event(
                Level::Info,
                &format!(
                    "check finished, {} of {} resolved, {} alert(s)",
                    resolved,
                    cfg.apps.len(),
                    alerts.len()
                ),
            )?;
        }
    }

    if !auto {
        if hits == 0 {
            println!("\nNo threshold hit. Details in the log.");
        } else if alerts.is_empty() {
            println!("\nThreshold hit, already notified. Details in the log.");
        } else {
            println!("\n{} alert(s) sent.", alerts.len());
        }
    }
    Ok(())
}

fn verify_sources(client: &Client, base: &PriceInfo, appid: u64, auto: bool) {
    let mut diffs = Vec::new();

    match client.fetch_appdetails(appid) {
        Ok(a) => {
            if let (Some(x), Some(y)) = (base.final_cents, a.final_cents) {
                if x != y {
                    diffs.push(format!("price {x} != {y}"));
                }
            }
            if base.discount_pct != a.discount_pct && a.final_cents.is_some() {
                diffs.push(format!(
                    "discount {}% != {}%",
                    base.discount_pct, a.discount_pct
                ));
            }
        }
        Err(_) => diffs.push("appdetails unavailable".into()),
    }

    match client.fetch_html(appid) {
        Ok(h) => {
            if let (Some(x), Some(y)) = (base.final_cents, h.final_cents) {
                if x != y {
                    diffs.push(format!("html price {y} != {x}"));
                }
            }
        }
        Err(_) => diffs.push("html unavailable".into()),
    }

    if !auto {
        if diffs.is_empty() {
            println!("    sources agree ({})", base.source);
        } else {
            println!("    sources differ: {}", diffs.join("; "));
        }
    }
}

pub fn cmd_history(appid: Option<u64>) -> Result<()> {
    let cfg = Config::load()?;
    let state = State::load()?;

    let targets: Vec<(u64, String)> = match appid {
        Some(id) => vec![(
            id,
            cfg.find(id)
                .map(|a| a.name.clone())
                .or_else(|| state.app(id).map(|s| s.name.clone()))
                .unwrap_or_default(),
        )],
        None => state
            .apps
            .iter()
            .map(|(k, v)| (k.parse::<u64>().unwrap_or(0), v.name.clone()))
            .collect(),
    };

    if targets.is_empty() {
        println!("No history yet. Run `steam-watch check` first.");
        return Ok(());
    }

    for (id, name) in targets {
        let Some(st) = state.app(id) else {
            println!("{id} {name}: no records");
            continue;
        };
        println!(
            "\n{} {}",
            id,
            if name.is_empty() { &st.name } else { &name }
        );
        println!(
            "{:<19} {:>10} {:>10} {:>6}  ends",
            "time", "final", "original", "discount"
        );
        for p in st
            .history
            .iter()
            .rev()
            .take(30)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            let f = p
                .final_cents
                .map(|c| format!("¥{:.2}", c as f64 / 100.0))
                .unwrap_or_else(|| "-".into());
            let o = p
                .orig_cents
                .map(|c| format!("¥{:.2}", c as f64 / 100.0))
                .unwrap_or_else(|| "-".into());
            let e = p
                .ends
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                .map(|d| d.with_timezone(&Local).format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| "-".into());
            println!(
                "{:<19} {:>10} {:>10} {:>5}%  {}",
                &p.ts[..19.min(p.ts.len())],
                f,
                o,
                p.pct,
                e
            );
        }
        if let Some(low) = st.lowest {
            println!("lowest seen: ¥{:.2}", low as f64 / 100.0);
        }
    }
    Ok(())
}

pub fn cmd_log(tail: usize) -> Result<()> {
    let logger = Logger::open()?;
    let lines = logger.tail(tail)?;
    if lines.is_empty() {
        println!("Log is empty: {}", logger.path().display());
        return Ok(());
    }
    for line in lines {
        println!("{}", line.split('\t').collect::<Vec<_>>().join("  "));
    }
    println!("\nfull log: {}", logger.path().display());
    Ok(())
}

pub fn cmd_config(
    min_discount: Option<i32>,
    country: Option<String>,
    language: Option<String>,
    notify: Option<bool>,
) -> Result<()> {
    let mut cfg = Config::load()?;
    let changed =
        min_discount.is_some() || country.is_some() || language.is_some() || notify.is_some();

    if let Some(v) = min_discount {
        if !(0..=100).contains(&v) {
            anyhow::bail!("threshold must be between 0 and 100");
        }
        cfg.min_discount = v;
    }
    if let Some(v) = country {
        cfg.country = v;
    }
    if let Some(v) = language {
        cfg.language = v;
    }
    if let Some(v) = notify {
        cfg.notify = v;
    }

    if changed {
        cfg.save()?;
    }

    println!("config:       {}", Config::path().display());
    println!("min_discount: {}%", cfg.min_discount);
    println!("country:      {}", cfg.country);
    println!("language:     {}", cfg.language);
    println!("notify:       {}", if cfg.notify { "on" } else { "off" });
    println!("apps:         {}", cfg.apps.len());
    Ok(())
}

pub fn cmd_install(at: &str) -> Result<()> {
    println!("{}", schedule::imp::install(at)?);
    Ok(())
}

pub fn cmd_uninstall() -> Result<()> {
    println!("{}", schedule::imp::uninstall()?);
    Ok(())
}

pub fn cmd_status() -> Result<()> {
    println!("schedule: {}", schedule::imp::status()?);
    let cfg = Config::load()?;
    println!(
        "watching {} game(s), threshold {}%",
        cfg.apps.len(),
        cfg.min_discount
    );
    println!("config: {}", Config::path().display());
    println!("state:  {}", Config::state_path().display());
    println!("log:    {}", Config::log_dir().join("check.log").display());
    Ok(())
}

pub fn cmd_test_notify() -> Result<()> {
    notify::send(
        "Steam price drop",
        "Test notification: Split Fiction -50%, ¥99.00",
    )?;
    println!("Test notification sent.");
    Ok(())
}
