//! 任务型重复（plan §3.10.5，D12）：做完一次才生成下一次；没做就一直是同一条，不堆积、不补欠账。
//!
//! 下一次的到期 = 严格晚于 `max(完成当天的逻辑日, 本次到期日)` 的第一个匹配日。
//! 例（每周一、三，本次到期周一）：周四补做 → 下周一；周日提前勾选 → 周三。

use super::model::RepeatRule;
use crate::error::{CoreError, Result};
use chrono::{Datelike, NaiveDate};

impl RepeatRule {
    /// 解析库里的文本：`daily` | `weekdays` | `weekly:1,3`。
    pub fn parse(s: &str) -> Option<RepeatRule> {
        match s {
            "daily" => Some(RepeatRule::Daily),
            "weekdays" => Some(RepeatRule::Weekdays),
            _ => {
                let rest = s.strip_prefix("weekly:")?;
                let mut days: Vec<u8> = rest
                    .split(',')
                    .map(|p| p.trim().parse::<u8>().ok())
                    .collect::<Option<Vec<u8>>>()?;
                days.sort_unstable();
                days.dedup();
                let r = RepeatRule::Weekly { days };
                r.validate().ok().map(|_| r)
            }
        }
    }

    pub fn to_db(&self) -> String {
        match self {
            RepeatRule::Daily => "daily".into(),
            RepeatRule::Weekdays => "weekdays".into(),
            RepeatRule::Weekly { days } => {
                let mut d = days.clone();
                d.sort_unstable();
                d.dedup();
                let parts: Vec<String> = d.iter().map(|x| x.to_string()).collect();
                format!("weekly:{}", parts.join(","))
            }
        }
    }

    pub fn validate(&self) -> Result<()> {
        if let RepeatRule::Weekly { days } = self {
            if days.is_empty() || days.iter().any(|d| !(1..=7).contains(d)) {
                return Err(CoreError::Invalid(
                    "每周重复至少选一天（周一到周日）".into(),
                ));
            }
        }
        Ok(())
    }

    pub fn matches(&self, d: NaiveDate) -> bool {
        let wd = d.weekday().number_from_monday() as u8; // 1..=7
        match self {
            RepeatRule::Daily => true,
            RepeatRule::Weekdays => wd <= 5,
            RepeatRule::Weekly { days } => days.contains(&wd),
        }
    }

    /// 严格晚于 `d` 的第一个匹配日。
    pub fn next_after(&self, d: NaiveDate) -> NaiveDate {
        let mut c = d;
        for _ in 0..7 {
            c = c.succ_opt().unwrap_or(c);
            if self.matches(c) {
                return c;
            }
        }
        // 只有规则非法（每周但没选日子）才会走到这里；validate 已拦截，兜底按一周后。
        d + chrono::Duration::days(7)
    }
}

/// 完成一次后，下一次的到期日。
pub fn next_due_day(rule: &RepeatRule, completed_day: NaiveDate, due_day: NaiveDate) -> NaiveDate {
    rule.next_after(completed_day.max(due_day))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::day;

    #[test]
    fn parse_and_format() {
        assert_eq!(RepeatRule::parse("daily"), Some(RepeatRule::Daily));
        let w = RepeatRule::parse("weekly:3,1,3").unwrap();
        assert_eq!(w, RepeatRule::Weekly { days: vec![1, 3] });
        assert_eq!(w.to_db(), "weekly:1,3");
        assert_eq!(RepeatRule::parse("weekly:"), None);
        assert_eq!(RepeatRule::parse("weekly:8"), None);
        assert_eq!(RepeatRule::parse("monthly"), None);
    }

    #[test]
    fn weekly_mon_wed_examples() {
        // 2026-11-30 是周一
        let r = RepeatRule::Weekly { days: vec![1, 3] };
        let due_mon = day("2026-11-30");
        // 周四补做 → 下周一
        assert_eq!(
            next_due_day(&r, day("2026-12-03"), due_mon),
            day("2026-12-07")
        );
        // 周日提前勾选 → 周三
        assert_eq!(
            next_due_day(&r, day("2026-11-29"), due_mon),
            day("2026-12-02")
        );
        // 拖了好几个周期才做：只生成一次，从完成日往后找
        assert_eq!(
            next_due_day(&r, day("2026-12-20"), due_mon),
            day("2026-12-21")
        );
    }

    #[test]
    fn daily_and_weekdays() {
        assert_eq!(
            next_due_day(&RepeatRule::Daily, day("2026-12-05"), day("2026-12-01")),
            day("2026-12-06")
        );
        // 2026-12-04 是周五
        assert_eq!(
            next_due_day(&RepeatRule::Weekdays, day("2026-12-04"), day("2026-12-04")),
            day("2026-12-07")
        );
    }
}
