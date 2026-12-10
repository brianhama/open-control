use std::{fmt, str::FromStr};

/// Raw log4cplus severity. Unknown integers survive native helper conversions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LogLevel(pub i32);

impl LogLevel {
    pub const ALL: Self = Self(i32::MIN);
    pub const NOT_SET: Self = Self(-1);
    pub const TRACE: Self = Self(0);
    pub const DEBUG: Self = Self(10_000);
    pub const INFO: Self = Self(20_000);
    pub const WARN: Self = Self(30_000);
    pub const ERROR: Self = Self(40_000);
    pub const FATAL: Self = Self(50_000);
    pub const OFF: Self = Self(60_000);

    pub(crate) fn permits(self, event: Self) -> bool {
        self < Self::OFF && event < Self::OFF && event >= self
    }
}

/// `c4::Logger::logLxToLevel(int)` (LX/syslog-like input).
pub const fn log_lx_to_level(level: i32) -> i32 {
    match level {
        1..=3 => 40_000,
        4 => 30_000,
        5..=6 => 20_000,
        7 => 10_000,
        other => other,
    }
}

/// `c4::Logger::logLevelToLx(int)`; deliberately not an inverse.
pub const fn log_level_to_lx(level: i32) -> i32 {
    match level {
        1..=7 => level,
        ..=0 | 8..=10_000 => 7,
        10_001..=20_000 => 6,
        20_001..=30_000 => 4,
        30_001..=40_000 => 3,
        _ => 0,
    }
}

/// Exact symbolic strings/ranges from `c4::Logger::logLevelToString(int)`.
pub const fn log_level_to_string(level: i32) -> &'static str {
    match level {
        ..=-1 => "l4c::NOT_SET_LOG_LEVEL",
        0 => "l4c::TRACE_LOG_LEVEL",
        1..=10_000 => "l4c::DEBUG_LOG_LEVEL",
        10_001..=20_000 => "l4c::INFO_LOG_LEVEL",
        20_001..=30_000 => "l4c::WARN_LOG_LEVEL",
        30_001..=40_000 => "l4c::ERROR_LOG_LEVEL",
        40_001..=50_000 => "l4c::FATAL_LOG_LEVEL",
        _ => "l4c::OFF_LOG_LEVEL",
    }
}

impl fmt::Display for LogLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match *self {
            Self::ALL => "ALL",
            Self::NOT_SET => "NOT_SET",
            Self::TRACE => "TRACE",
            Self::DEBUG => "DEBUG",
            Self::INFO => "INFO",
            Self::WARN => "WARN",
            Self::ERROR => "ERROR",
            Self::FATAL => "FATAL",
            Self::OFF => "OFF",
            _ => return self.0.fmt(f),
        };
        f.write_str(name)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("unknown logging level: {0}")]
pub struct ParseLevelError(pub String);

impl FromStr for LogLevel {
    type Err = ParseLevelError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(match text.trim().to_ascii_uppercase().as_str() {
            "ALL" => Self::ALL,
            "NOT_SET" | "NOTSET" => Self::NOT_SET,
            "TRACE" => Self::TRACE,
            "DEBUG" => Self::DEBUG,
            "INFO" => Self::INFO,
            "WARN" | "WARNING" => Self::WARN,
            "ERROR" => Self::ERROR,
            "FATAL" => Self::FATAL,
            "OFF" => Self::OFF,
            _ => Self(
                text.trim()
                    .parse()
                    .map_err(|_| ParseLevelError(text.into()))?,
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovered_lx_vectors_include_asymmetric_and_raw_edges() {
        for (input, expected) in [
            (-1, -1),
            (0, 0),
            (1, 40_000),
            (2, 40_000),
            (3, 40_000),
            (4, 30_000),
            (5, 20_000),
            (6, 20_000),
            (7, 10_000),
            (8, 8),
            (i32::MAX, i32::MAX),
        ] {
            assert_eq!(log_lx_to_level(input), expected);
        }
        for (input, expected) in [
            (i32::MIN, 7),
            (-1, 7),
            (0, 7),
            (1, 1),
            (7, 7),
            (8, 7),
            (10_000, 7),
            (10_001, 6),
            (20_000, 6),
            (20_001, 4),
            (30_000, 4),
            (30_001, 3),
            (40_000, 3),
            (40_001, 0),
            (i32::MAX, 0),
        ] {
            assert_eq!(log_level_to_lx(input), expected);
        }
    }

    #[test]
    fn symbolic_level_strings_match_native_ranges() {
        for (input, name) in [
            (-1, "NOT_SET"),
            (0, "TRACE"),
            (1, "DEBUG"),
            (10_000, "DEBUG"),
            (10_001, "INFO"),
            (20_000, "INFO"),
            (20_001, "WARN"),
            (30_001, "ERROR"),
            (40_001, "FATAL"),
            (50_000, "FATAL"),
            (50_001, "OFF"),
        ] {
            assert_eq!(log_level_to_string(input), format!("l4c::{name}_LOG_LEVEL"));
        }
    }
}
