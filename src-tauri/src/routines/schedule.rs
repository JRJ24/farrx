//! Schedule kinds and next-run computation (local wall-clock time).

use chrono::{Datelike, Duration, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};

pub const MIN_INTERVAL_MINUTES: u32 = 15;
pub const MAX_INTERVAL_MINUTES: u32 = 7 * 24 * 60;
/// Format of every stored local timestamp.
pub const TS_FORMAT: &str = "%Y-%m-%dT%H:%M:%S";

/// When a routine runs. Days of the week are 1 = lunes … 7 = domingo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Schedule {
    /// One local date and time, `YYYY-MM-DDTHH:MM`.
    Once { at: String },
    /// Every day at `HH:MM`.
    Daily { time: String },
    /// On the given days at `HH:MM`.
    Weekly { days: Vec<u8>, time: String },
    /// Every `minutes` minutes (at least 15).
    Interval { minutes: u32 },
}

fn parse_time(raw: &str) -> Result<NaiveTime, String> {
    let bad = || format!("Hora no válida: «{raw}». Usa el formato HH:MM (por ejemplo 09:00).");
    let (h, m) = raw.trim().split_once(':').ok_or_else(bad)?;
    let digits = |s: &str, max_len: usize| {
        !s.is_empty() && s.len() <= max_len && s.chars().all(|c| c.is_ascii_digit())
    };
    if !digits(h, 2) || m.len() != 2 || !digits(m, 2) {
        return Err(bad());
    }
    NaiveTime::from_hms_opt(
        h.parse().map_err(|_| bad())?,
        m.parse().map_err(|_| bad())?,
        0,
    )
    .ok_or_else(bad)
}

fn parse_once(raw: &str) -> Result<NaiveDateTime, String> {
    let t = raw.trim();
    NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(t, TS_FORMAT))
        .map_err(|_| format!("Fecha y hora no válidas: «{raw}». Usa el formato AAAA-MM-DDTHH:MM."))
}

const DAY_NAMES: [&str; 7] = [
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
    "domingo",
];

impl Schedule {
    /// Checks the schedule and returns its normalized form (sorted days, `HH:MM`).
    pub fn validated(self) -> Result<Schedule, String> {
        match self {
            Schedule::Once { at } => {
                let at = parse_once(&at)?;
                Ok(Schedule::Once {
                    at: at.format("%Y-%m-%dT%H:%M").to_string(),
                })
            }
            Schedule::Daily { time } => Ok(Schedule::Daily {
                time: parse_time(&time)?.format("%H:%M").to_string(),
            }),
            Schedule::Weekly { mut days, time } => {
                if days.is_empty() {
                    return Err("Elige al menos un día de la semana.".into());
                }
                if days.iter().any(|d| !(1..=7).contains(d)) {
                    return Err("Los días de la semana van de 1 (lunes) a 7 (domingo).".into());
                }
                days.sort_unstable();
                days.dedup();
                Ok(Schedule::Weekly {
                    days,
                    time: parse_time(&time)?.format("%H:%M").to_string(),
                })
            }
            Schedule::Interval { minutes } => {
                if minutes < MIN_INTERVAL_MINUTES {
                    return Err(format!(
                        "El intervalo mínimo es de {MIN_INTERVAL_MINUTES} minutos."
                    ));
                }
                if minutes > MAX_INTERVAL_MINUTES {
                    return Err(format!(
                        "El intervalo máximo es de {MAX_INTERVAL_MINUTES} minutos (7 días)."
                    ));
                }
                Ok(Schedule::Interval { minutes })
            }
        }
    }

    /// The first run strictly after `after`; `None` when there is none (a `once` in the past).
    /// Expects a validated schedule; an unparsable one has no next run.
    pub fn next_after(&self, after: NaiveDateTime) -> Option<NaiveDateTime> {
        match self {
            Schedule::Once { at } => parse_once(at).ok().filter(|at| *at > after),
            Schedule::Daily { time } => {
                let t = parse_time(time).ok()?;
                (0..=1).find_map(|d| {
                    let at = (after.date() + Duration::days(d)).and_time(t);
                    (at > after).then_some(at)
                })
            }
            Schedule::Weekly { days, time } => {
                let t = parse_time(time).ok()?;
                (0..=7).find_map(|d| {
                    let date = after.date() + Duration::days(d);
                    let day = u8::try_from(date.weekday().number_from_monday()).ok()?;
                    let at = date.and_time(t);
                    (days.contains(&day) && at > after).then_some(at)
                })
            }
            Schedule::Interval { minutes } => Some(after + Duration::minutes(i64::from(*minutes))),
        }
    }

    /// Spanish description, e.g. "cada lunes a las 09:00".
    pub fn describe(&self) -> String {
        match self {
            Schedule::Once { at } => match parse_once(at) {
                Ok(at) => format!("una vez el {}", at.format("%d/%m/%Y a las %H:%M")),
                Err(_) => "una vez".into(),
            },
            Schedule::Daily { time } => format!("todos los días a las {time}"),
            Schedule::Weekly { days, time } => {
                if (1..=7).all(|d| days.contains(&d)) {
                    return format!("todos los días a las {time}");
                }
                let names: Vec<&str> = days
                    .iter()
                    .filter_map(|d| DAY_NAMES.get(usize::from(*d).wrapping_sub(1)).copied())
                    .collect();
                let list = match names.split_last() {
                    Some((last, rest)) if !rest.is_empty() => {
                        format!("{} y {last}", rest.join(", "))
                    }
                    Some((last, _)) => (*last).to_string(),
                    None => String::new(),
                };
                format!("cada {list} a las {time}")
            }
            Schedule::Interval { minutes } => match minutes {
                60 => "cada hora".into(),
                m if m % 60 == 0 => format!("cada {} horas", m / 60),
                m => format!("cada {m} minutos"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use serde_json::json;

    fn dt(y: i32, m: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, mi, 0)
            .unwrap()
    }

    fn daily(t: &str) -> Schedule {
        Schedule::Daily { time: t.into() }
    }
    fn weekly(days: &[u8], t: &str) -> Schedule {
        Schedule::Weekly {
            days: days.to_vec(),
            time: t.into(),
        }
    }

    #[test]
    fn daily_runs_today_if_still_ahead_else_tomorrow() {
        let s = daily("09:00");
        assert_eq!(
            s.next_after(dt(2025, 6, 2, 8, 0)),
            Some(dt(2025, 6, 2, 9, 0))
        );
        // Strictly after: the exact run time moves to the next day.
        assert_eq!(
            s.next_after(dt(2025, 6, 2, 9, 0)),
            Some(dt(2025, 6, 3, 9, 0))
        );
        assert_eq!(
            s.next_after(dt(2025, 6, 2, 23, 59)),
            Some(dt(2025, 6, 3, 9, 0))
        );
        // Month and year ends.
        assert_eq!(
            s.next_after(dt(2025, 12, 31, 10, 0)),
            Some(dt(2026, 1, 1, 9, 0))
        );
    }

    #[test]
    fn weekly_picks_the_next_listed_day() {
        // 2025-06-02 is a Monday.
        let s = weekly(&[1, 3], "09:00");
        assert_eq!(
            s.next_after(dt(2025, 6, 2, 8, 0)),
            Some(dt(2025, 6, 2, 9, 0))
        );
        assert_eq!(
            s.next_after(dt(2025, 6, 2, 9, 30)),
            Some(dt(2025, 6, 4, 9, 0))
        );
        assert_eq!(
            s.next_after(dt(2025, 6, 4, 9, 30)),
            Some(dt(2025, 6, 9, 9, 0))
        );
    }

    #[test]
    fn weekly_wraps_across_the_end_of_the_week() {
        // Sunday 2025-06-08 evening, routine only on Monday.
        let s = weekly(&[1], "09:00");
        assert_eq!(
            s.next_after(dt(2025, 6, 8, 20, 0)),
            Some(dt(2025, 6, 9, 9, 0))
        );
        // Only Sunday, asked on Sunday after the time: next Sunday.
        let s = weekly(&[7], "09:00");
        assert_eq!(
            s.next_after(dt(2025, 6, 8, 10, 0)),
            Some(dt(2025, 6, 15, 9, 0))
        );
        // Saturday + Monday, asked on Saturday after the time: Monday.
        let s = weekly(&[6, 1], "09:00");
        assert_eq!(
            s.next_after(dt(2025, 6, 7, 10, 0)),
            Some(dt(2025, 6, 9, 9, 0))
        );
    }

    #[test]
    fn once_in_the_past_has_no_next_run() {
        let s = Schedule::Once {
            at: "2025-06-02T09:00".into(),
        };
        assert_eq!(
            s.next_after(dt(2025, 6, 2, 8, 59)),
            Some(dt(2025, 6, 2, 9, 0))
        );
        assert_eq!(s.next_after(dt(2025, 6, 2, 9, 0)), None);
        assert_eq!(s.next_after(dt(2025, 6, 3, 9, 0)), None);
    }

    #[test]
    fn interval_counts_from_the_reference_time() {
        let s = Schedule::Interval { minutes: 45 };
        assert_eq!(
            s.next_after(dt(2025, 6, 2, 8, 30)),
            Some(dt(2025, 6, 2, 9, 15))
        );
        assert_eq!(
            s.next_after(dt(2025, 6, 2, 23, 30)),
            Some(dt(2025, 6, 3, 0, 15))
        );
    }

    #[test]
    fn validation_normalizes() {
        assert_eq!(daily("9:05").validated().unwrap(), daily("09:05"));
        assert_eq!(
            weekly(&[5, 1, 5, 3], "07:30").validated().unwrap(),
            weekly(&[1, 3, 5], "07:30")
        );
        assert_eq!(
            Schedule::Once {
                at: "2030-01-02T03:04:59".into()
            }
            .validated()
            .unwrap(),
            Schedule::Once {
                at: "2030-01-02T03:04".into()
            }
        );
        assert!(Schedule::Interval { minutes: 15 }.validated().is_ok());
    }

    #[test]
    fn validation_rejects_bad_schedules_with_spanish_messages() {
        for bad in [
            daily("24:00"),
            daily("09:60"),
            daily("9"),
            daily(""),
            daily("09:00:00"),
            weekly(&[], "09:00"),
            weekly(&[0], "09:00"),
            weekly(&[8], "09:00"),
            weekly(&[1], "nope"),
            Schedule::Once {
                at: "mañana".into(),
            },
            Schedule::Once {
                at: "2025-13-40T10:00".into(),
            },
            Schedule::Interval { minutes: 14 },
            Schedule::Interval { minutes: 0 },
            Schedule::Interval {
                minutes: MAX_INTERVAL_MINUTES + 1,
            },
        ] {
            let e = bad.clone().validated().unwrap_err();
            assert!(!e.is_empty(), "{bad:?}");
        }
        assert!(Schedule::Interval { minutes: 14 }
            .validated()
            .unwrap_err()
            .contains("15"));
    }

    #[test]
    fn json_shape_is_the_ui_contract() {
        let s: Schedule =
            serde_json::from_value(json!({"kind":"weekly","days":[1,3],"time":"09:00"})).unwrap();
        assert_eq!(s, weekly(&[1, 3], "09:00"));
        assert_eq!(
            serde_json::to_value(Schedule::Interval { minutes: 30 }).unwrap(),
            json!({"kind":"interval","minutes":30})
        );
        assert!(
            serde_json::from_value::<Schedule>(json!({"kind":"daily","time":"09:00","x":1}))
                .is_err()
        );
        assert!(serde_json::from_value::<Schedule>(json!({"kind":"monthly"})).is_err());
    }

    #[test]
    fn descriptions_are_spanish() {
        assert_eq!(daily("09:00").describe(), "todos los días a las 09:00");
        assert_eq!(weekly(&[1], "09:00").describe(), "cada lunes a las 09:00");
        assert_eq!(
            weekly(&[1, 3, 5], "18:30").describe(),
            "cada lunes, miércoles y viernes a las 18:30"
        );
        assert_eq!(
            weekly(&[1, 2, 3, 4, 5, 6, 7], "08:00").describe(),
            "todos los días a las 08:00"
        );
        assert_eq!(
            Schedule::Interval { minutes: 30 }.describe(),
            "cada 30 minutos"
        );
        assert_eq!(Schedule::Interval { minutes: 60 }.describe(), "cada hora");
        assert_eq!(
            Schedule::Interval { minutes: 120 }.describe(),
            "cada 2 horas"
        );
        assert_eq!(
            Schedule::Once {
                at: "2025-06-02T09:00".into()
            }
            .describe(),
            "una vez el 02/06/2025 a las 09:00"
        );
    }
}
