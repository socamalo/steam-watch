# steam-watch

A small CLI that watches Steam games and tells you when a deep discount lands. It checks once a day, stays silent unless a threshold is hit, and keeps a log of every check whether or not there is a discount.

## Features

- Watches any number of games by store URL or appid
- Notifies only when the discount threshold (default 70%) or your target price is reached
- Deduplicates: the same discount (same price and same end date) is announced once
- Writes a log line on every run, including "no discount"
- Keeps a price history and the lowest price seen per game
- Windows toast and macOS notification support
- Registers a daily scheduled task on Windows and macOS

## Install

```bash
cargo install --path .
```

Or build a release binary:

```bash
cargo build --release
# target/release/steam-watch
```

## Quick start

```bash
steam-watch add https://store.steampowered.com/app/2001120/
steam-watch check
steam-watch install --at 21:00
```

`add` also accepts a bare appid:

```bash
steam-watch add 2001120
```

## Commands

| Command | Description |
|---|---|
| `tui` | Interactive terminal UI |
| `add <url\|appid> [--target 99] [--min-discount 70] [--name "..."]` | Start watching a game |
| `remove <appid> [--purge]` | Stop watching; `--purge` also deletes its history |
| `list [--check]` | Table of games with current price, lowest seen, discount, and end date |
| `check [--dry-run] [--verify] [--auto]` | Run one check |
| `history [appid]` | Show price history |
| `log [--tail 20]` | Show recent log lines |
| `config [--min-discount N] [--country C] [--language L] [--notify on\|off]` | Show or change settings |
| `install [--at 21:00]` | Register a daily check |
| `uninstall` | Remove the daily check |
| `status` | Show schedule and file paths |
| `test-notify` | Send a test notification |

`check --dry-run` prints verdicts without writing state or notifying.
`check --verify` cross-checks the three data sources.
`check --auto` stays silent unless a threshold is hit; the scheduler uses this mode.

## Interactive UI

```bash
steam-watch tui
```

| Key | Action |
|---|---|
| `up` / `down`, `k` / `j` | Select a game |
| `r` | Refresh prices now |
| `a` | Add a game by URL or appid |
| `d` | Remove the selected game |
| `q` | Quit |

The table shows four facts per game: current price, lowest price ever seen, current discount percent, and the date the discount ends. A row turns red when the discount threshold is reached.

## How it decides

A game triggers a notification when any of these is true:

1. `discount_percent >= threshold` (default 70%)
2. `final_price <= target_price` (optional, per game)

The comparison is done in integer cents:

```
final_cents * 100 <= orig_cents * (100 - threshold)
```

so a 49.5% discount does not round up into a hit.

Deduplication key is `(appid, final_cents, discount_end)`. If the price drops further or a new discount period starts, you get a new notification.

## Data sources

Prices come from the official Steam store endpoints, cross-checked when you pass `--verify`:

| Source | Endpoint | Notes |
|---|---|---|
| Batch | `IStoreBrowseService/GetItems` | One request for all games, includes the discount end date |
| Single | `appdetails?filters=price_overview` | Fallback and cross-check |
| Web page | `/app/{id}/` purchase area | Final fallback |

The web page parser reads only the `#game_area_purchase` block, skips `freelicense` (friend pass) and `add_bundle_to_cart` (bundle) blocks, and ignores the recommendation strip.

## Storage

| Platform | Config | State | Log |
|---|---|---|---|
| Windows | `%APPDATA%\steam-watch\config.toml` | `%LOCALAPPDATA%\steam-watch\state.json` | `%LOCALAPPDATA%\steam-watch\logs\check.log` |
| macOS | `~/Library/Application Support/steam-watch/config.toml` | same directory, `state.json` | same directory, `logs/check.log` |

Example config:

```toml
min_discount = 70
country = "CN"
language = "english"
notify = true

[[apps]]
appid = 2001120
name = "Split Fiction"
target_price = 99.0
```

## Scheduling

**Windows** registers a task named `SteamWatch` that runs daily at the given time. It starts a `.vbs` wrapper so no console window flashes. Missed runs start as soon as the machine is available.

**macOS** writes `~/Library/LaunchAgents/com.steamwatch.daily.plist` and bootstraps it with `launchctl`.

```bash
steam-watch install --at 21:00
steam-watch status
steam-watch uninstall
```

## Notifications

- **Windows**: WinRT toast through PowerShell `-EncodedCommand` (UTF-16LE), so non-ASCII characters are safe. If the toast does not appear, check Settings → System → Notifications for `steam-watch`.
- **macOS**: `osascript display notification`. The first time, macOS asks for permission.

If notification delivery fails, the message is printed to stderr and written to the log, so a hit is never lost.

## Log format

Tab-separated, one line per check:

```
2026-12-14 21:00:03	INFO	2001120	Split Fiction	¥198.00	<- ¥198.00	0%	-	no discount
2026-12-18 21:00:04	ALERT	2001120	Split Fiction	¥99.00	<- ¥198.00	50%	5d left	discount 50% >= 50%
```

## Development

```bash
cargo test
cargo clippy -- -D warnings
cargo fmt --check
```

The test suite covers price parsing, appid extraction, HTML purchase-area parsing (discount, no discount, recommendation strip, friend pass, bundle), threshold boundaries, deduplication, history capping, and config/state round trips.

## License

MIT. See [LICENSE](LICENSE).
