//! R-23 of specs/notifications.md: which notifications are due.

use std::collections::HashSet;

use jiff::civil::{Date, Time};
use jiff::{SignedDuration, Timestamp, ToSpan, ZonedDateTime};

use crate::date::parse_clock;
use crate::format::Lang;
use crate::i18n::{fill, t};
use crate::text::lower;
use crate::zone::instant;

/// How long after its moment a notification still goes out, when a tick was late.
pub const WINDOW: SignedDuration = SignedDuration::from_mins(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Water,
    Gym,
    Meals,
    Custom,
}

#[derive(Clone, Debug)]
pub struct Reminder {
    pub id: i64,
    pub kind: Kind,
    /// Of a custom one.
    pub title: String,
    pub enabled: bool,
    /// "HH:MM": the first water slot, the time of the gym or of a custom one.
    pub start: String,
    /// The last water slot.
    pub end: String,
    pub every_min: i64,
    /// Bit 0 is Monday, bit 6 Sunday.
    pub days: i64,
    /// Minutes before the time: gym and meals.
    pub lead_min: i64,
    /// Water: quiet once the goal is reached or when some was logged in the last hour.
    pub skip_done: bool,
}

impl Reminder {
    /// The built-in ones, as every user starts: all off.
    pub fn built_in() -> [Self; 3] {
        let base = |kind, start: &str, days, lead_min| Self {
            id: 0,
            kind,
            title: String::new(),
            enabled: false,
            start: start.to_owned(),
            end: "20:00".to_owned(),
            every_min: 120,
            days,
            lead_min,
            skip_done: kind == Kind::Water,
        };
        [
            base(Kind::Water, "08:00", 127, 0),
            base(Kind::Gym, "18:30", 0b1_0101, 30),
            base(Kind::Meals, "", 127, 10),
        ]
    }

    /// What may be saved. The title is already trimmed.
    pub fn is_valid(&self) -> bool {
        valid_times(&self.start, "")
            && (1..=127).contains(&self.days)
            && (0..=240).contains(&self.lead_min)
            && self.title.chars().count() <= 200
            && match self.kind {
                Kind::Water => {
                    valid_times(&self.start, &self.end) && (30..=720).contains(&self.every_min)
                }
                Kind::Custom => !self.title.trim().is_empty(),
                Kind::Gym | Kind::Meals => true,
            }
    }

    fn on(&self, day: Date) -> bool {
        self.days & (1 << day.weekday().to_monday_zero_offset()) != 0
    }
}

/// A start written `HH:MM` and an end after it, or no end.
pub fn valid_times(start: &str, end: &str) -> bool {
    let valid = |s: &str| s.len() == 5 && parse_clock(s).is_some();
    valid(start) && (end.is_empty() || valid(end) && end > start)
}

/// A meal of the day that has a time.
#[derive(Clone, Debug)]
pub struct MealSlot {
    pub id: i64,
    pub name: String,
    pub start: String,
    pub note: String,
}

#[derive(Clone, Copy, Debug)]
pub struct WaterState {
    pub total_ml: i64,
    pub target_ml: i64,
    /// When some was last logged, today.
    pub last: Option<Timestamp>,
}

/// What the notifications of a user depend on, besides the reminder.
#[derive(Clone, Debug)]
pub struct Moment {
    /// In the user's time zone.
    pub now: ZonedDateTime,
    pub window: SignedDuration,
    pub lang: Lang,
    /// Those of today that have a time.
    pub meals: Vec<MealSlot>,
    /// Those of tomorrow: with a lead time, one just after midnight is announced today (DV-64).
    pub meals_tomorrow: Vec<MealSlot>,
    /// The meals to be quiet for, by name in lower case.
    pub muted: HashSet<String>,
    pub water: Option<WaterState>,
}

impl Moment {
    /// The moment `mins` minutes after midnight of `day` on the clock, before it when negative:
    /// 08:00 stays 08:00 on the days the clocks change.
    fn at(&self, day: Date, mins: i64) -> Option<Timestamp> {
        let local = day.to_datetime(Time::midnight());
        let local = local.checked_add(mins.minutes()).ok()?;
        instant(local, self.now.time_zone()).ok()
    }

    fn is_due(&self, day: Date, mins: i64) -> bool {
        let now = self.now.timestamp();
        let late = |at| now.duration_since(at);
        self.at(day, mins)
            .is_some_and(|at| at <= now && late(at) < self.window)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Makes it go out once. It ends with the time set, so that a time moved later goes out again
    /// (DV-65).
    pub key: String,
    pub title: String,
    pub body: String,
    /// A newer notification takes the place of an older one with the same tag.
    pub tag: String,
}

/// The local time is in the band; `22:00` to `07:00` runs through midnight.
pub fn is_quiet(now: Time, from: &str, to: &str) -> bool {
    let now = i64::from(now.hour()) * 60 + i64::from(now.minute());
    let (from, to) = (minutes(from), minutes(to));
    if from <= to {
        from <= now && now < to
    } else {
        now >= from || now < to
    }
}

/// Minutes after midnight; 0 for what is not a time.
fn minutes(clock: &str) -> i64 {
    let time = parse_clock(clock).unwrap_or_default();
    i64::from(time.hour()) * 60 + i64::from(time.minute())
}

pub fn due(r: &Reminder, m: &Moment) -> Vec<Event> {
    if !r.enabled {
        return Vec::new();
    }
    let today = m.now.date();
    let at = |clock: &str| fill(m.lang, "notify.at", &[("Time", clock)]);
    match r.kind {
        Kind::Water if r.on(today) => water(r, m, today),
        Kind::Gym => {
            // Tomorrow's too: with a lead time, a session just after midnight is announced the
            // evening before.
            let days = [Some(today), today.tomorrow().ok()].into_iter().flatten();
            let days = days.filter(|d| r.on(*d) && m.is_due(*d, minutes(&r.start) - r.lead_min));
            days.map(|day| Event {
                key: format!("gym:{day}:{}", r.start),
                title: t(m.lang, "notify.gym.title"),
                body: at(&r.start),
                tag: "nutreek-gym".to_owned(),
            })
            .collect()
        }
        Kind::Meals => {
            let loud = |meal: &&MealSlot| !m.muted.contains(&lower(&meal.name));
            let today_and_tomorrow = [
                (Some(today), &m.meals),
                (today.tomorrow().ok(), &m.meals_tomorrow),
            ];
            let days = today_and_tomorrow.into_iter();
            let days = days.filter_map(|(day, meals)| Some((day.filter(|d| r.on(*d))?, meals)));
            days.flat_map(|(day, meals)| {
                let due = move |meal: &&MealSlot| m.is_due(day, minutes(&meal.start) - r.lead_min);
                let meals = meals.iter().filter(loud).filter(due);
                meals.map(move |meal| Event {
                    key: format!("meal:{}:{day}:{}", meal.id, meal.start),
                    title: meal.name.clone(),
                    body: if meal.note.is_empty() {
                        at(&meal.start)
                    } else {
                        format!("{} · {}", meal.note, meal.start)
                    },
                    tag: format!("nutreek-meal-{}", meal.id),
                })
            })
            .collect()
        }
        Kind::Custom if r.on(today) && m.is_due(today, minutes(&r.start)) => vec![Event {
            key: format!("custom:{}:{today}:{}", r.id, r.start),
            title: r.title.clone(),
            body: String::new(),
            tag: format!("nutreek-custom-{}", r.id),
        }],
        _ => Vec::new(),
    }
}

fn water(r: &Reminder, m: &Moment, today: Date) -> Vec<Event> {
    let now = m.now.timestamp();
    let lately = |at| now.duration_since(at) < SignedDuration::from_hours(1);
    let done = |w: WaterState| w.total_ml >= w.target_ml || w.last.is_some_and(lately);
    if r.every_min <= 0 || r.skip_done && m.water.is_some_and(done) {
        return Vec::new();
    }
    let body = m.water.map(|w| {
        let (total, target) = (w.total_ml.to_string(), w.target_ml.to_string());
        let args = [("Done", &*total), ("Target", &*target)];
        fill(m.lang, "notify.water.body", &args)
    });
    let body = body.unwrap_or_default();
    let step = usize::try_from(r.every_min).unwrap_or(usize::MAX);
    let slots = (minutes(&r.start)..=minutes(&r.end)).step_by(step);
    let slots = slots.filter(|slot| m.is_due(today, *slot));
    slots
        .filter_map(|slot| {
            // The time the clock shows, which is another one for a slot the clocks skip.
            let shown = m
                .at(today, slot)?
                .to_zoned_datetime(m.now.time_zone().clone());
            Some(Event {
                key: format!("water:{today}:{}", shown.strftime("%H:%M")),
                title: t(m.lang, "notify.water.title"),
                body: body.clone(),
                tag: "nutreek-water".to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::TimeZone;

    /// The first of March 2026 is a Sunday.
    fn moment(day: i8, hour: i8, minute: i8) -> Moment {
        let now = Date::constant(2026, 3, day).at(hour, minute, 0, 0);
        Moment {
            now: now.to_zoned_datetime(TimeZone::UTC).unwrap(),
            window: WINDOW,
            lang: Lang::En,
            meals: Vec::new(),
            meals_tomorrow: Vec::new(),
            muted: HashSet::new(),
            water: None,
        }
    }

    fn reminder(kind: Kind, start: &str, lead_min: i64) -> Reminder {
        Reminder {
            id: 5,
            kind,
            title: "Pill".to_owned(),
            enabled: true,
            start: start.to_owned(),
            end: String::new(),
            every_min: 0,
            days: 127,
            lead_min,
            skip_done: false,
        }
    }

    fn keys(r: &Reminder, m: &Moment) -> Vec<String> {
        due(r, m).into_iter().map(|e| e.key).collect()
    }

    fn slot(start: &str) -> MealSlot {
        MealSlot {
            id: 7,
            name: "Snack".to_owned(),
            start: start.to_owned(),
            note: String::new(),
        }
    }

    #[test]
    fn a_meal_after_midnight_is_announced_the_evening_before() {
        let meals = reminder(Kind::Meals, "", 30);
        let mut evening = moment(2, 23, 45);
        evening.meals_tomorrow = vec![slot("00:15")];
        assert_eq!(keys(&meals, &evening), ["meal:7:2026-03-03:00:15"]);
        // Only when the reminder is on that day: Tuesday is not a Monday.
        let mondays = Reminder { days: 1, ..meals };
        assert_eq!(keys(&mondays, &evening), Vec::<String>::new());
    }

    #[test]
    fn a_reminder_moved_later_goes_out_again() {
        for kind in [Kind::Gym, Kind::Custom, Kind::Meals] {
            let sent = |start: &str, minute| {
                let mut m = moment(2, 12, minute);
                m.meals = vec![slot(start)];
                keys(&reminder(kind, start, 0), &m)
            };
            let (first, later) = (sent("12:00", 0), sent("12:30", 30));
            assert_eq!((first.len(), later.len()), (1, 1), "{kind:?}");
            assert_ne!(first, later);
        }
    }
}
