use crate::config::AppCfg;
use crate::steam::PriceInfo;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Free,
    ComingSoon,
    NoPrice,
    NoDiscount,
    BelowThreshold,
    Hit,
}

impl Verdict {
    pub fn should_notify(self) -> bool {
        matches!(self, Verdict::Hit)
    }
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub verdict: Verdict,
    pub reason: String,
}

pub fn judge(info: &PriceInfo, cfg: &AppCfg, global_threshold: i32) -> Decision {
    if info.is_coming_soon {
        return decision(Verdict::ComingSoon, "not released yet");
    }
    if info.is_free {
        return decision(Verdict::Free, "free to play");
    }
    let (final_cents, orig_cents) = match (info.final_cents, info.orig_cents) {
        (Some(f), Some(o)) if o > 0 => (f, o),
        _ => return decision(Verdict::NoPrice, "price unavailable"),
    };
    if final_cents <= 0 {
        return decision(Verdict::Free, "price is zero");
    }

    let threshold = cfg.min_discount.unwrap_or(global_threshold);

    if final_cents * 100 <= orig_cents * (100 - threshold) as i64 {
        return decision(
            Verdict::Hit,
            format!("discount {}% >= {}%", info.discount_pct, threshold),
        );
    }

    if let Some(target) = cfg.target_price {
        let target_cents = (target * 100.0).round() as i64;
        if final_cents <= target_cents {
            return decision(
                Verdict::Hit,
                format!("{} <= target {:.2}", info.final_display(), target),
            );
        }
    }

    if info.discount_pct > 0 {
        decision(
            Verdict::BelowThreshold,
            format!("discount {}% < {}%", info.discount_pct, threshold),
        )
    } else {
        decision(Verdict::NoDiscount, "no discount")
    }
}

fn decision(verdict: Verdict, reason: impl Into<String>) -> Decision {
    Decision {
        verdict,
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(final_c: i64, orig_c: i64) -> PriceInfo {
        let pct = (((orig_c - final_c) as f64 * 100.0) / orig_c as f64).round() as i32;
        PriceInfo {
            appid: 2001120,
            name: "Split Fiction".into(),
            is_free: false,
            is_coming_soon: false,
            final_cents: Some(final_c),
            orig_cents: Some(orig_c),
            discount_pct: pct,
            discount_end: None,
            currency_symbol: "¥".into(),
            source: "t",
        }
    }

    fn cfg(target: Option<f64>, min: Option<i32>) -> AppCfg {
        AppCfg {
            appid: 2001120,
            name: "Split Fiction".into(),
            target_price: target,
            min_discount: min,
        }
    }

    #[test]
    fn full_price_no_discount() {
        let d = judge(&info(19800, 19800), &cfg(None, None), 50);
        assert_eq!(d.verdict, Verdict::NoDiscount);
        assert!(!d.verdict.should_notify());
    }

    #[test]
    fn exactly_50_percent_hits() {
        let d = judge(&info(9900, 19800), &cfg(None, None), 50);
        assert_eq!(d.verdict, Verdict::Hit);
        assert!(d.verdict.should_notify());
    }

    #[test]
    fn forty_nine_percent_misses() {
        let d = judge(&info(10100, 19800), &cfg(None, None), 50);
        assert_eq!(d.verdict, Verdict::BelowThreshold);
        assert!(!d.verdict.should_notify());
    }

    #[test]
    fn rounding_edge_hits() {
        let d = judge(&info(9899, 19800), &cfg(None, None), 50);
        assert_eq!(d.verdict, Verdict::Hit);
    }

    #[test]
    fn per_app_threshold_overrides() {
        let d = judge(&info(13860, 19800), &cfg(None, Some(30)), 50);
        assert_eq!(d.verdict, Verdict::Hit);
    }

    #[test]
    fn target_price_hits_without_pct() {
        let d = judge(&info(14800, 19800), &cfg(Some(150.0), None), 50);
        assert_eq!(d.verdict, Verdict::Hit);
        assert!(d.reason.contains("target"));
    }

    #[test]
    fn target_price_not_reached() {
        let d = judge(&info(15840, 19800), &cfg(Some(100.0), None), 50);
        assert_eq!(d.verdict, Verdict::BelowThreshold);
    }

    #[test]
    fn free_game() {
        let mut i = info(0, 0);
        i.is_free = true;
        assert_eq!(judge(&i, &cfg(None, None), 50).verdict, Verdict::Free);
    }

    #[test]
    fn coming_soon() {
        let mut i = info(19800, 19800);
        i.is_coming_soon = true;
        assert_eq!(judge(&i, &cfg(None, None), 50).verdict, Verdict::ComingSoon);
    }

    #[test]
    fn missing_price() {
        let mut i = info(19800, 19800);
        i.final_cents = None;
        i.orig_cents = None;
        assert_eq!(judge(&i, &cfg(None, None), 50).verdict, Verdict::NoPrice);
    }
}
