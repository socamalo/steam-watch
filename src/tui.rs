use crate::config::{AppCfg, Config};
use crate::judge::{judge, Verdict};
use crate::steam::{extract_appid, Client, PriceInfo};
use crate::store::{Point, State};
use anyhow::{anyhow, Result};
use chrono::Local;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Cell, Paragraph, Row, Table, TableState};
use ratatui::Frame;
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

enum Msg {
    Refreshed(Result<HashMap<u64, PriceInfo>, String>),
    Added(Result<u64, String>),
}

struct RowData {
    appid: u64,
    name: String,
    final_cents: Option<i64>,
    orig_cents: Option<i64>,
    lowest: Option<i64>,
    pct: i32,
    ends: Option<i64>,
    hit: bool,
}

struct Ui {
    cfg: Config,
    state: State,
    rows: Vec<RowData>,
    table: TableState,
    status: String,
    refreshing: bool,
    input: Option<String>,
    confirm_delete: bool,
    quit: bool,
    last_check: Option<String>,
}

impl Ui {
    fn new(cfg: Config, state: State) -> Self {
        let mut ui = Ui {
            cfg,
            state,
            rows: Vec::new(),
            table: TableState::default(),
            status: String::new(),
            refreshing: false,
            input: None,
            confirm_delete: false,
            quit: false,
            last_check: None,
        };
        ui.rebuild_from_state();
        if !ui.rows.is_empty() {
            ui.table.select(Some(0));
        }
        ui
    }

    fn rebuild_from_state(&mut self) {
        self.rows = self
            .cfg
            .apps
            .iter()
            .map(|app| {
                let st = self.state.app(app.appid);
                let last = st.and_then(|s| s.history.last());
                RowData {
                    appid: app.appid,
                    name: if app.name.is_empty() {
                        format!("appid {}", app.appid)
                    } else {
                        app.name.clone()
                    },
                    final_cents: last.and_then(|p| p.final_cents),
                    orig_cents: last.and_then(|p| p.orig_cents),
                    lowest: st.and_then(|s| s.lowest),
                    pct: last.map(|p| p.pct).unwrap_or(0),
                    ends: last.and_then(|p| p.ends),
                    hit: false,
                }
            })
            .collect();
    }

    fn apply_batch(&mut self, batch: &HashMap<u64, PriceInfo>) {
        let ts = Local::now().format("%Y-%m-%dT%H:%M:%S%:z").to_string();
        for row in &mut self.rows {
            let Some(p) = batch.get(&row.appid) else {
                continue;
            };
            if !p.name.is_empty() {
                row.name = p.name.clone();
            }
            row.final_cents = p.final_cents;
            row.orig_cents = p.orig_cents;
            row.pct = p.discount_pct;
            row.ends = p.discount_end;
            row.hit = self
                .cfg
                .find(row.appid)
                .map(|a| judge(p, a, self.cfg.min_discount).verdict == Verdict::Hit)
                .unwrap_or(false);
            self.state.record(
                row.appid,
                &row.name,
                &Point {
                    ts: ts.clone(),
                    final_cents: p.final_cents,
                    orig_cents: p.orig_cents,
                    pct: p.discount_pct,
                    ends: p.discount_end,
                },
            );
            row.lowest = self.state.app(row.appid).and_then(|s| s.lowest);
        }
        let _ = self.state.save();
        self.last_check = Some(Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    }

    fn next(&mut self) {
        if self.rows.is_empty() {
            return;
        }
        let i = self.table.selected().unwrap_or(0);
        self.table.select(Some((i + 1).min(self.rows.len() - 1)));
    }

    fn prev(&mut self) {
        if self.rows.is_empty() {
            return;
        }
        let i = self.table.selected().unwrap_or(0);
        self.table.select(Some(i.saturating_sub(1)));
    }

    fn delete_selected(&mut self) {
        let Some(i) = self.table.selected() else {
            return;
        };
        let Some(row) = self.rows.get(i) else {
            return;
        };
        let appid = row.appid;
        if let Err(e) = remove_game(appid) {
            self.status = format!("remove failed: {e}");
            return;
        }
        self.cfg.apps.retain(|a| a.appid != appid);
        self.rows.retain(|r| r.appid != appid);
        if self.rows.is_empty() {
            self.table.select(None);
        } else if i >= self.rows.len() {
            self.table.select(Some(self.rows.len() - 1));
        }
        self.status = format!("removed {appid}");
    }
}

fn remove_game(appid: u64) -> Result<()> {
    let mut cfg = Config::load()?;
    cfg.apps.retain(|a| a.appid != appid);
    cfg.save()
}

fn add_game(input: &str) -> Result<u64> {
    let appid = extract_appid(input).ok_or_else(|| anyhow!("cannot parse appid"))?;
    let mut cfg = Config::load()?;
    if cfg.find(appid).is_some() {
        return Ok(appid);
    }
    let client = Client::new(&cfg.country, &cfg.language);
    let name = client
        .fetch_appdetails(appid)
        .map(|p| p.name)
        .unwrap_or_default();
    cfg.apps.push(AppCfg {
        appid,
        name,
        target_price: None,
        min_discount: None,
    });
    cfg.save()?;
    Ok(appid)
}

fn spawn_refresh(tx: mpsc::Sender<Msg>, cfg: Config) {
    std::thread::spawn(move || {
        let client = Client::new(&cfg.country, &cfg.language);
        let ids: Vec<u64> = cfg.apps.iter().map(|a| a.appid).collect();
        let res = client.fetch_batch(&ids).map_err(|e| e.to_string());
        let _ = tx.send(Msg::Refreshed(res));
    });
}

pub fn run() -> Result<()> {
    let mut terminal = ratatui::init();
    let result = run_app(&mut terminal);
    ratatui::restore();
    result
}

fn run_app(terminal: &mut ratatui::DefaultTerminal) -> Result<()> {
    let mut ui = Ui::new(Config::load()?, State::load()?);
    let (tx, rx) = mpsc::channel();

    if !ui.cfg.apps.is_empty() {
        spawn_refresh(tx.clone(), ui.cfg.clone());
        ui.refreshing = true;
        ui.status = "refreshing...".into();
    } else {
        ui.status = "press a to add a game".into();
    }

    while !ui.quit {
        terminal.draw(|f| render(f, &mut ui))?;

        if event::poll(Duration::from_millis(150))? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    handle_key(&mut ui, key, &tx);
                }
            }
        }

        while let Ok(msg) = rx.try_recv() {
            match msg {
                Msg::Refreshed(Ok(batch)) => {
                    ui.apply_batch(&batch);
                    ui.refreshing = false;
                    ui.status = "refreshed".into();
                }
                Msg::Refreshed(Err(e)) => {
                    ui.refreshing = false;
                    ui.status = format!("refresh failed: {e}");
                }
                Msg::Added(Ok(appid)) => {
                    ui.cfg = Config::load()?;
                    ui.state = State::load()?;
                    ui.rebuild_from_state();
                    if ui.table.selected().is_none() && !ui.rows.is_empty() {
                        ui.table.select(Some(0));
                    }
                    ui.status = format!("added {appid}");
                    spawn_refresh(tx.clone(), ui.cfg.clone());
                    ui.refreshing = true;
                }
                Msg::Added(Err(e)) => {
                    ui.status = format!("add failed: {e}");
                }
            }
        }
    }
    Ok(())
}

fn handle_key(ui: &mut Ui, key: KeyEvent, tx: &mpsc::Sender<Msg>) {
    if let Some(buf) = &mut ui.input {
        match key.code {
            KeyCode::Esc => {
                ui.input = None;
                ui.status = "cancelled".into();
            }
            KeyCode::Enter => {
                let raw = buf.clone();
                ui.input = None;
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let res = add_game(&raw).map_err(|e| e.to_string());
                    let _ = tx.send(Msg::Added(res));
                });
                ui.status = "adding...".into();
            }
            KeyCode::Backspace => {
                buf.pop();
            }
            KeyCode::Char(c) => buf.push(c),
            _ => {}
        }
        return;
    }

    if ui.confirm_delete {
        match key.code {
            KeyCode::Char('y') => ui.delete_selected(),
            _ => ui.status = "cancelled".into(),
        }
        ui.confirm_delete = false;
        return;
    }

    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => ui.quit = true,
        KeyCode::Char('r') => {
            if !ui.cfg.apps.is_empty() {
                spawn_refresh(tx.clone(), ui.cfg.clone());
                ui.refreshing = true;
                ui.status = "refreshing...".into();
            }
        }
        KeyCode::Char('a') => {
            ui.input = Some(String::new());
            ui.status.clear();
        }
        KeyCode::Char('d') => {
            if ui.table.selected().is_some() {
                ui.confirm_delete = true;
                ui.status = "delete selected game? (y/n)".into();
            }
        }
        KeyCode::Down | KeyCode::Char('j') => ui.next(),
        KeyCode::Up | KeyCode::Char('k') => ui.prev(),
        _ => {}
    }
}

pub fn money(cents: i64) -> String {
    format!("¥{:.2}", cents as f64 / 100.0)
}

pub fn ends_label(ends: Option<i64>) -> String {
    let Some(e) = ends else {
        return "-".into();
    };
    let secs = e - Local::now().timestamp();
    if secs <= 0 {
        return "-".into();
    }
    chrono::DateTime::from_timestamp(e, 0)
        .map(|d| d.with_timezone(&Local).format("%m-%d").to_string())
        .unwrap_or_else(|| "-".into())
}

fn render(f: &mut Frame, ui: &mut Ui) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .split(f.area());

    let mut title = vec![
        Span::styled(
            " steam-watch",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  {} game(s)", ui.rows.len()),
            Style::default().fg(Color::Gray),
        ),
        Span::styled(
            format!(
                "  {}",
                ui.last_check
                    .as_deref()
                    .map(|t| format!("last check {t}"))
                    .unwrap_or_else(|| "not checked yet".into())
            ),
            Style::default().fg(Color::DarkGray),
        ),
    ];
    if ui.refreshing {
        title.push(Span::styled(
            "  refreshing...",
            Style::default().fg(Color::Yellow),
        ));
    }
    f.render_widget(Paragraph::new(Line::from(title)), chunks[0]);

    let head = Row::new(vec!["Game", "Now", "Lowest", "Off", "Until"])
        .style(Style::default().add_modifier(Modifier::BOLD));
    let rows: Vec<Row> = ui
        .rows
        .iter()
        .map(|r| {
            let style = if r.hit {
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
            } else if r.pct > 0 {
                Style::default().fg(Color::Green)
            } else {
                Style::default()
            };
            Row::new(vec![
                Cell::from(r.name.clone()),
                Cell::from(r.final_cents.map(money).unwrap_or_else(|| "-".into())),
                Cell::from(r.lowest.map(money).unwrap_or_else(|| "-".into())),
                Cell::from(if r.pct > 0 {
                    format!("-{}%", r.pct)
                } else {
                    "-".into()
                }),
                Cell::from(ends_label(r.ends)),
            ])
            .style(style)
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(34),
            Constraint::Length(12),
            Constraint::Length(12),
            Constraint::Length(7),
            Constraint::Length(9),
        ],
    )
    .flex(ratatui::layout::Flex::Start)
    .header(head)
    .block(Block::default().borders(Borders::ALL))
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));
    f.render_stateful_widget(table, chunks[1], &mut ui.table);

    let footer = if let Some(buf) = &ui.input {
        format!("add game (URL or appid): {buf}   [Enter] confirm  [Esc] cancel")
    } else if ui.confirm_delete {
        "delete selected game? (y/n)".to_string()
    } else if ui.status.is_empty() {
        "q quit   r refresh   a add   d delete   up/down select".to_string()
    } else {
        format!("{}   |   q quit  r refresh  a add  d delete", ui.status)
    };
    f.render_widget(
        Paragraph::new(footer).style(Style::default().fg(Color::DarkGray)),
        chunks[2],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn sample_ui() -> Ui {
        let mut cfg = Config::default();
        cfg.apps.push(AppCfg {
            appid: 2001120,
            name: "Split Fiction".into(),
            target_price: None,
            min_discount: None,
        });
        let mut ui = Ui::new(cfg, State::default());
        ui.rows = vec![RowData {
            appid: 2001120,
            name: "Split Fiction".into(),
            final_cents: Some(19800),
            orig_cents: Some(19800),
            lowest: Some(19800),
            pct: 0,
            ends: None,
            hit: false,
        }];
        ui.table.select(Some(0));
        ui
    }

    fn draw(ui: &mut Ui, w: u16, h: u16) -> String {
        let backend = TestBackend::new(w, h);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, ui)).unwrap();
        terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    #[test]
    fn renders_all_columns() {
        let mut ui = sample_ui();
        let screen = draw(&mut ui, 90, 20);
        assert!(screen.contains("Game"));
        assert!(screen.contains("Now"));
        assert!(screen.contains("Lowest"));
        assert!(screen.contains("Off"));
        assert!(screen.contains("Until"));
        assert!(screen.contains("Split Fiction"));
        assert!(screen.contains("198.00"));
    }

    #[test]
    fn shows_discount_and_lowest() {
        let mut ui = sample_ui();
        ui.rows[0].final_cents = Some(1980);
        ui.rows[0].lowest = Some(1980);
        ui.rows[0].pct = 90;
        ui.rows[0].hit = true;
        let screen = draw(&mut ui, 90, 20);
        assert!(screen.contains("-90%"));
        assert!(screen.contains("19.80"));
    }
}
