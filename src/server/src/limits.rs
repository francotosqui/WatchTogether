//! Room limits an installation may set (#187). Unset keeps the defaults.

use std::ops::RangeInclusive;
use std::time::Duration;

/// The most `MAX_QUEUE_ITEMS` accepts: saved sessions are read up to it, so
/// lowering the limit doesn't make one unreadable.
pub const QUEUE_ITEMS_CEILING: usize = 100;

/// `rooms` and `rooms_per_user` of 0 mean no limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoomLimits {
    pub participants_per_room: usize,
    pub queue_items: usize,
    pub rooms: usize,
    pub rooms_per_user: usize,
    /// How long a paused room nobody touches stays open.
    pub idle_timeout: Option<Duration>,
}

impl Default for RoomLimits {
    fn default() -> Self {
        Self {
            participants_per_room: 20,
            queue_items: 20,
            rooms: 0,
            rooms_per_user: 0,
            idle_timeout: None,
        }
    }
}

impl RoomLimits {
    pub fn from_env() -> Result<Self, String> {
        // An unreadable value is refused like any other bad one, not ignored.
        Self::from_values(|name| {
            std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
        })
    }

    /// Never clamps: a value outside its range stops the server.
    pub fn from_values(read: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let number = |name: &str, default: usize, range: RangeInclusive<usize>| {
            let Some(value) = read(name) else {
                return Ok(default);
            };
            value
                .parse()
                .ok()
                .filter(|number| range.contains(number))
                .ok_or_else(|| {
                    format!(
                        "{name} must be an integer from {} to {}",
                        range.start(),
                        range.end()
                    )
                })
        };
        let default = Self::default();
        let idle_minutes = match read("ROOM_IDLE_TIMEOUT_MINUTES") {
            None => 0,
            Some(value) => value
                .parse::<u64>()
                .ok()
                .filter(|minutes| *minutes == 0 || (5..=1440).contains(minutes))
                .ok_or("ROOM_IDLE_TIMEOUT_MINUTES must be 0 or an integer from 5 to 1440")?,
        };
        Ok(Self {
            participants_per_room: number(
                "MAX_PARTICIPANTS_PER_ROOM",
                default.participants_per_room,
                2..=100,
            )?,
            queue_items: number(
                "MAX_QUEUE_ITEMS",
                default.queue_items,
                1..=QUEUE_ITEMS_CEILING,
            )?,
            rooms: number("MAX_ROOMS", default.rooms, 0..=1000)?,
            rooms_per_user: number("MAX_ROOMS_PER_USER", default.rooms_per_user, 0..=100)?,
            idle_timeout: (idle_minutes > 0).then(|| Duration::from_secs(idle_minutes * 60)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &str, value: &str) -> Result<RoomLimits, String> {
        RoomLimits::from_values(|asked| (asked == name).then(|| value.to_string()))
    }

    #[test]
    fn nothing_set_keeps_the_defaults() {
        assert_eq!(
            RoomLimits::from_values(|_| None),
            Ok(RoomLimits {
                participants_per_room: 20,
                queue_items: 20,
                rooms: 0,
                rooms_per_user: 0,
                idle_timeout: None,
            })
        );
    }

    #[test]
    fn each_limit_takes_both_ends_of_its_range_and_nothing_outside() {
        type Read = fn(&RoomLimits) -> usize;
        let cases: [(&str, usize, usize, Read); 4] = [
            ("MAX_PARTICIPANTS_PER_ROOM", 2, 100, |l| {
                l.participants_per_room
            }),
            ("MAX_QUEUE_ITEMS", 1, 100, |l| l.queue_items),
            ("MAX_ROOMS", 0, 1000, |l| l.rooms),
            ("MAX_ROOMS_PER_USER", 0, 100, |l| l.rooms_per_user),
        ];
        for (name, low, high, read) in cases {
            for value in [low, high] {
                let limits = with(name, &value.to_string()).unwrap();
                assert_eq!(read(&limits), value, "{name}={value}");
            }
            let error = format!("{name} must be an integer from {low} to {high}");
            let below = low.checked_sub(1).map(|value| value.to_string());
            for value in [
                below.unwrap_or_else(|| "-1".into()),
                (high + 1).to_string(),
                "many".into(),
                "-5".into(),
                "2.5".into(),
                String::new(),
            ] {
                assert_eq!(with(name, &value), Err(error.clone()), "{name}={value:?}");
            }
        }
    }

    #[test]
    fn the_idle_timeout_is_off_or_from_five_minutes_to_a_day() {
        let timeout = |value| with("ROOM_IDLE_TIMEOUT_MINUTES", value).map(|l| l.idle_timeout);
        assert_eq!(timeout("0"), Ok(None));
        assert_eq!(timeout("5"), Ok(Some(Duration::from_secs(300))));
        assert_eq!(timeout("1440"), Ok(Some(Duration::from_secs(86_400))));
        for value in ["1", "4", "1441", "-5", "soon", ""] {
            assert_eq!(
                timeout(value),
                Err("ROOM_IDLE_TIMEOUT_MINUTES must be 0 or an integer from 5 to 1440".into()),
                "{value:?}"
            );
        }
    }
}
