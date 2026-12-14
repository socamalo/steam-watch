use anyhow::{anyhow, Context, Result};
use std::collections::HashMap;
use std::time::Duration;

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug, Clone, PartialEq)]
pub struct PriceInfo {
    pub appid: u64,
    pub name: String,
    pub is_free: bool,
    pub is_coming_soon: bool,
    pub final_cents: Option<i64>,
    pub orig_cents: Option<i64>,
    pub discount_pct: i32,
    pub discount_end: Option<i64>,
    pub currency_symbol: String,
    pub source: &'static str,
}

impl PriceInfo {
    pub fn money(&self, cents: i64) -> String {
        format!("{}{:.2}", self.currency_symbol, cents as f64 / 100.0)
    }

    pub fn final_display(&self) -> String {
        self.final_cents
            .map(|c| self.money(c))
            .unwrap_or_else(|| "-".to_string())
    }

    pub fn orig_display(&self) -> String {
        self.orig_cents
            .map(|c| self.money(c))
            .unwrap_or_else(|| "-".to_string())
    }

    pub fn days_left(&self, now: i64) -> Option<i64> {
        self.discount_end.map(|e| {
            let secs = e - now;
            if secs <= 0 {
                0
            } else {
                (secs + 86_399) / 86_400
            }
        })
    }
}

pub struct Client {
    http: reqwest::blocking::Client,
    pub country: String,
    pub language: String,
}

impl Client {
    pub fn new(country: &str, language: &str) -> Self {
        let http = reqwest::blocking::Client::builder()
            .user_agent(UA)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .expect("failed to build HTTP client");
        Client {
            http,
            country: country.to_string(),
            language: language.to_string(),
        }
    }

    fn with_retry<F>(&self, url: &str, call: F) -> Result<String>
    where
        F: Fn() -> reqwest::Result<reqwest::blocking::Response>,
    {
        let mut last_err = String::new();
        for attempt in 0..3 {
            match call() {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        return resp.text().context("failed to read response body");
                    }
                    last_err = format!("HTTP {}", status.as_u16());
                    if status.is_client_error() && status.as_u16() != 429 {
                        return Err(anyhow!("HTTP {}", status.as_u16()));
                    }
                }
                Err(e) => last_err = format!("network error: {e}"),
            }
            if attempt < 2 {
                std::thread::sleep(Duration::from_millis([500u64, 1500u64][attempt]));
            }
        }
        Err(anyhow!("request to {url} failed: {last_err}"))
    }

    fn get(&self, url: &str) -> Result<String> {
        self.with_retry(url, || self.http.get(url).send())
    }

    fn get_query(&self, url: &str, params: &[(&str, &str)]) -> Result<String> {
        self.with_retry(url, || self.http.get(url).query(params).send())
    }

    fn get_json(&self, url: &str) -> Result<serde_json::Value> {
        let body = self.get(url)?;
        let preview: String = body.chars().take(200).collect();
        serde_json::from_str(&body).with_context(|| format!("invalid JSON: {preview}"))
    }

    pub fn fetch_batch(&self, appids: &[u64]) -> Result<HashMap<u64, PriceInfo>> {
        if appids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids: Vec<serde_json::Value> = appids
            .iter()
            .map(|id| serde_json::json!({ "appid": id }))
            .collect();
        let payload = serde_json::json!({
            "ids": ids,
            "context": {
                "language": self.language,
                "country_code": self.country,
                "steam_realm": 1
            },
            "data_request": { "include_basic_info": true }
        });
        let payload_str = payload.to_string();
        let body = self.get_query(
            "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/",
            &[
                ("origin", "https://store.steampowered.com"),
                ("input_json", &payload_str),
            ],
        )?;
        let v: serde_json::Value = serde_json::from_str(&body)?;
        let items = v
            .pointer("/response/store_items")
            .and_then(|x| x.as_array())
            .ok_or_else(|| anyhow!("IStoreBrowse response has no store_items"))?;

        let mut out = HashMap::new();
        for it in items {
            let Some(appid) = it.get("appid").and_then(|x| x.as_u64()) else {
                continue;
            };
            let name = it
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let is_free = it.get("is_free").and_then(|x| x.as_bool()).unwrap_or(false);
            let is_coming_soon = it
                .pointer("/release/is_coming_soon")
                .and_then(|x| x.as_bool())
                .unwrap_or(false);

            let bpo = it.get("best_purchase_option");
            let final_str = bpo
                .and_then(|b| b.get("formatted_final_price"))
                .and_then(|x| x.as_str())
                .unwrap_or("");
            let orig_str = bpo
                .and_then(|b| b.get("formatted_original_price"))
                .and_then(|x| x.as_str())
                .unwrap_or("");

            let mut final_cents = parse_money(final_str);
            let mut orig_cents = parse_money(orig_str);
            let mut discount_end = None;

            if let Some(d) = bpo
                .and_then(|b| b.get("active_discounts"))
                .and_then(|x| x.as_array())
                .and_then(|a| a.first())
            {
                let amount: i64 = d
                    .get("discount_amount")
                    .and_then(|x| x.as_str())
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
                discount_end = d.get("discount_end_date").and_then(|x| x.as_i64());
                if amount > 0 {
                    if let Some(f) = final_cents {
                        orig_cents = Some(f + amount);
                    }
                }
            }

            if is_free {
                final_cents = Some(0);
                orig_cents = Some(0);
            }
            if orig_cents.is_none() {
                orig_cents = final_cents;
            }

            let discount_pct = match (orig_cents, final_cents) {
                (Some(o), Some(f)) if o > 0 && f < o => {
                    (((o - f) as f64 * 100.0) / o as f64).round() as i32
                }
                _ => 0,
            };

            out.insert(
                appid,
                PriceInfo {
                    appid,
                    name,
                    is_free,
                    is_coming_soon,
                    final_cents,
                    orig_cents,
                    discount_pct,
                    discount_end,
                    currency_symbol: currency_symbol(final_str).unwrap_or_else(|| "¥".into()),
                    source: "getitems",
                },
            );
        }
        Ok(out)
    }

    pub fn fetch_appdetails(&self, appid: u64) -> Result<PriceInfo> {
        let url = format!(
            "https://store.steampowered.com/api/appdetails?appids={appid}&cc={}&l={}&filters=price_overview,release_date,basic",
            self.country, self.language
        );
        let v = self.get_json(&url)?;
        let root = v
            .get(appid.to_string())
            .ok_or_else(|| anyhow!("appdetails has no entry for {appid}"))?;
        if root.get("success").and_then(|x| x.as_bool()) != Some(true) {
            return Err(anyhow!("appdetails reported failure"));
        }
        let data = root
            .get("data")
            .ok_or_else(|| anyhow!("appdetails has no data"))?;
        let name = data
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let is_free = data
            .get("is_free")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);
        let is_coming_soon = data
            .pointer("/release_date/coming_soon")
            .and_then(|x| x.as_bool())
            .unwrap_or(false);

        let (final_cents, orig_cents, discount_pct, symbol) = match data.get("price_overview") {
            Some(p) => (
                p.get("final").and_then(|x| x.as_i64()),
                p.get("initial").and_then(|x| x.as_i64()),
                p.get("discount_percent")
                    .and_then(|x| x.as_i64())
                    .unwrap_or(0) as i32,
                p.get("final_formatted")
                    .and_then(|x| x.as_str())
                    .and_then(currency_symbol)
                    .unwrap_or_else(|| "¥".into()),
            ),
            None => (None, None, 0, "¥".to_string()),
        };

        Ok(PriceInfo {
            appid,
            name,
            is_free,
            is_coming_soon,
            final_cents: if is_free { Some(0) } else { final_cents },
            orig_cents: if is_free { Some(0) } else { orig_cents },
            discount_pct,
            discount_end: None,
            currency_symbol: symbol,
            source: "appdetails",
        })
    }

    pub fn fetch_html(&self, appid: u64) -> Result<PriceInfo> {
        let url = format!(
            "https://store.steampowered.com/app/{appid}/?cc={}&l={}",
            self.country, self.language
        );
        let html = self.get(&url)?;
        parse_html_price(appid, &html)
    }
}

pub fn parse_money(s: &str) -> Option<i64> {
    let clean: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if clean.is_empty() {
        return None;
    }
    let v: f64 = clean.parse().ok()?;
    if !v.is_finite() || v < 0.0 {
        return None;
    }
    Some((v * 100.0).round() as i64)
}

pub fn currency_symbol(s: &str) -> Option<String> {
    s.chars()
        .find(|c| !c.is_ascii_digit() && *c != '.' && *c != ',' && !c.is_whitespace())
        .map(|c| c.to_string())
}

pub fn extract_appid(s: &str) -> Option<u64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<u64>() {
        return Some(n);
    }
    let lower = s.to_ascii_lowercase();
    let idx = lower.find("/app/")? + 5;
    let digits: String = s[idx..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

pub fn parse_html_price(appid: u64, html: &str) -> Result<PriceInfo> {
    let area = slice_purchase_area(html)
        .ok_or_else(|| anyhow!("purchase area not found (age gate or region block?)"))?;

    let block = find_body_block(area).unwrap_or(area);
    let block = &block[..block.len().min(6000)];

    let title = extract_meta_title(html).unwrap_or_default();

    let final_cents =
        find_attr_i64(block, "data-price-final").or_else(|| extract_purchase_price_text(block));
    let discount_pct = find_attr_i64(block, "data-discount").unwrap_or(0) as i32;

    let orig_cents = if discount_pct > 0 {
        extract_after_class(block, "discount_original_price").and_then(|t| parse_money(&t))
    } else {
        final_cents
    };

    let symbol = extract_purchase_price_text_raw(block)
        .as_deref()
        .and_then(currency_symbol)
        .or_else(|| {
            extract_after_class(block, "discount_original_price")
                .as_deref()
                .and_then(currency_symbol)
        })
        .unwrap_or_else(|| "¥".into());

    Ok(PriceInfo {
        appid,
        name: title,
        is_free: false,
        is_coming_soon: block.contains("game_area_comingsoon"),
        final_cents,
        orig_cents,
        discount_pct,
        discount_end: None,
        currency_symbol: symbol,
        source: "html",
    })
}

fn slice_purchase_area(html: &str) -> Option<&str> {
    let attr = html.find("id=\"game_area_purchase\"")?;
    let div_start = html[..attr].rfind("<div")?;
    let end = find_div_end(html, div_start)?;
    Some(&html[div_start..end])
}

fn find_div_end(html: &str, div_start: usize) -> Option<usize> {
    let b = html.as_bytes();
    let mut i = div_start;
    let mut depth = 0i32;
    while i < b.len() {
        if b[i..].starts_with(b"<div ") || b[i..].starts_with(b"<div>") {
            depth += 1;
            i += 4;
        } else if b[i..].starts_with(b"</div>") {
            depth -= 1;
            i += 6;
            if depth == 0 {
                return Some(i);
            }
        } else {
            i += 1;
        }
    }
    None
}

fn find_body_block(area: &str) -> Option<&str> {
    const ANCHOR: &str = "<div class=\"game_area_purchase_game\"";
    let mut pos = 0usize;
    while let Some(rel) = area[pos..].find(ANCHOR) {
        let abs = pos + rel;
        let search_from = abs + ANCHOR.len();
        let end = area[search_from..]
            .find(ANCHOR)
            .map(|j| search_from + j)
            .unwrap_or_else(|| area.len().min(abs + 8000));
        let block = &area[abs..end];
        pos = search_from;
        if block.contains("freelicense") || block.contains("add_bundle_to_cart") {
            continue;
        }
        return Some(block);
    }
    None
}

fn find_attr_i64(hay: &str, attr: &str) -> Option<i64> {
    let key = format!("{attr}=\"");
    let i = hay.find(&key)? + key.len();
    let digits: String = hay[i..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn extract_after_class(hay: &str, class: &str) -> Option<String> {
    let i = hay.find(class)?;
    let rest = &hay[i..];
    let gt = rest.find('>')? + 1;
    let after = &rest[gt..];
    let end = after.find('<')?;
    Some(after[..end].to_string())
}

fn extract_purchase_price_text_raw(seg: &str) -> Option<String> {
    let key = "game_purchase_price";
    let i = seg.find(key)?;
    let rest = &seg[i..];
    let gt = rest.find('>')? + 1;
    let after = &rest[gt..];
    let end = after.find('<')?;
    Some(after[..end].trim().to_string())
}

fn extract_purchase_price_text(seg: &str) -> Option<i64> {
    let txt = extract_purchase_price_text_raw(seg)?;
    if txt.to_lowercase().contains("free") {
        return Some(0);
    }
    parse_money(&txt)
}

fn extract_meta_title(html: &str) -> Option<String> {
    let key = "<meta property=\"og:title\" content=\"";
    let i = html.find(key)? + key.len();
    let rest = &html[i..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_parse() {
        assert_eq!(parse_money("¥19.80"), Some(1980));
        assert_eq!(parse_money("¥ 198.00"), Some(19800));
        assert_eq!(parse_money("$49.99"), Some(4999));
        assert_eq!(parse_money("1,980.00"), Some(198000));
        assert_eq!(parse_money("Free"), None);
        assert_eq!(parse_money(""), None);
    }

    #[test]
    fn currency_symbol_extraction() {
        assert_eq!(currency_symbol("¥19.80").as_deref(), Some("¥"));
        assert_eq!(currency_symbol("$49.99").as_deref(), Some("$"));
    }

    #[test]
    fn appid_from_url() {
        assert_eq!(extract_appid("2001120"), Some(2001120));
        assert_eq!(
            extract_appid("https://store.steampowered.com/app/2001120/"),
            Some(2001120)
        );
        assert_eq!(
            extract_appid("https://store.steampowered.com/app/2001120/Split_Fiction/"),
            Some(2001120)
        );
        assert_eq!(
            extract_appid("https://store.steampowered.com/app/1426210"),
            Some(1426210)
        );
        assert_eq!(extract_appid("https://example.com/game"), None);
        assert_eq!(extract_appid("abc"), None);
    }

    #[test]
    fn html_discount_block() {
        let html = r#"<div id="game_area_purchase">
          <div class="game_area_purchase_game_wrapper">
            <div class="game_area_purchase_game" id="b1">
              <div class="discount_block" data-price-final="1980" data-discount="90">
                <div class="discount_original_price">¥ 198.00</div>
                <div class="discount_final_price">¥ 19.80</div>
              </div>
            </div>
          </div>
        </div>"#;
        let p = parse_html_price(534380, html).unwrap();
        assert_eq!(p.final_cents, Some(1980));
        assert_eq!(p.discount_pct, 90);
        assert_eq!(p.orig_cents, Some(19800));
    }

    #[test]
    fn html_no_discount() {
        let html = r#"<div id="game_area_purchase">
          <div class="game_area_purchase_game" id="b2">
            <div class="game_purchase_price price" data-price-final="19800">¥ 198.00</div>
          </div>
        </div>"#;
        let p = parse_html_price(2001120, html).unwrap();
        assert_eq!(p.final_cents, Some(19800));
        assert_eq!(p.discount_pct, 0);
        assert_eq!(p.orig_cents, Some(19800));
    }

    #[test]
    fn html_ignores_recommendations() {
        let html = r#"<div id="game_area_purchase">
            <div class="game_area_purchase_game">
              <div class="game_purchase_price price">¥ 198.00</div>
            </div>
          </div>
          <div class="recommendation" data-discount="75" data-price-final="2500">-75%</div>"#;
        let p = parse_html_price(1, html).unwrap();
        assert_eq!(p.discount_pct, 0);
        assert_eq!(p.final_cents, Some(19800));
    }

    #[test]
    fn html_skips_friend_pass() {
        let html = r#"<div id="game_area_purchase">
          <div class="game_area_purchase_game" id="free">
            <form action="https://store.steampowered.com/freelicense/addfreelicense/" method="POST"></form>
            <h2 class="title">Friend's Pass</h2>
          </div>
          <div class="game_area_purchase_game" id="body">
            <div class="game_purchase_price price" data-price-final="19800">¥ 198.00</div>
          </div>
        </div>"#;
        let p = parse_html_price(2001120, html).unwrap();
        assert_eq!(p.final_cents, Some(19800));
        assert_eq!(p.discount_pct, 0);
    }

    #[test]
    fn html_skips_bundle() {
        let html = r#"<div id="game_area_purchase">
          <div class="game_area_purchase_game" id="body">
            <div class="discount_block" data-price-final="9900" data-discount="50">
              <div class="discount_original_price">¥ 198.00</div>
            </div>
          </div>
          <div class="game_area_purchase_game_dropdown_subscription game_area_purchase_game" id="bundle">
            <form name="add_bundle_to_cart_64204" action="https://store.steampowered.com/cart/addtocart?redirect=1"></form>
            <div class="discount_block" data-price-final="2500" data-discount="75"></div>
          </div>
        </div>"#;
        let p = parse_html_price(1, html).unwrap();
        assert_eq!(p.final_cents, Some(9900));
        assert_eq!(p.discount_pct, 50);
    }

    #[test]
    fn days_left_rounds_up() {
        let p = PriceInfo {
            appid: 1,
            name: "x".into(),
            is_free: false,
            is_coming_soon: false,
            final_cents: Some(100),
            orig_cents: Some(200),
            discount_pct: 50,
            discount_end: Some(1000 + 3600),
            currency_symbol: "¥".into(),
            source: "t",
        };
        assert_eq!(p.days_left(1000), Some(1));
        assert_eq!(p.days_left(5000), Some(0));
    }
}
