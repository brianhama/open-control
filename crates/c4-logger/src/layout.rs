//! A bounded, explicit subset of log4cplus PatternLayout.
//!
//! `%d` uses UTC; `%D` uses explicit caller timezone context. The controller's
//! full locale/timezone behavior has not been established.

use crate::{Record, RecordContext};
use std::time::UNIX_EPOCH;
use time::{OffsetDateTime, UtcOffset};

pub const MAX_PATTERN_BYTES: usize = 16 * 1024;
pub const MAX_LAYOUT_OUTPUT_BYTES: usize = 1024 * 1024;
const MAX_WIDTH: usize = 1024;

#[derive(Debug, thiserror::Error)]
pub enum LayoutError {
    #[error("invalid or unsupported layout: {0}")]
    Invalid(String),
    #[error("layout output exceeds {MAX_LAYOUT_OUTPUT_BYTES} bytes")]
    OutputTooLarge,
    #[error("record timestamp is outside the supported calendar range")]
    TimestampOutOfRange,
    #[error("layout requires record context: {0}")]
    MissingContext(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternLayout {
    pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Literal(String),
    Field {
        field: Field,
        minimum: usize,
        maximum: Option<usize>,
        left_align: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Field {
    Message,
    Level,
    Category(Option<usize>),
    Newline,
    Thread,
    ThreadId,
    Hostname,
    ProcessId,
    Date(Vec<DatePiece>, bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DatePiece {
    Literal(String),
    Conversion(char),
}

impl PatternLayout {
    /// Supported conversions: `%%`, `%m`, `%p`, `%c`, `%c{N}`, `%n`, `%t`,
    /// `%D{...}`, `%h`, `%i` and `%T`. Fields accept a minimum width, `-` for left alignment,
    /// and `.N` for a maximum width. Maximum width discards leading Unicode
    /// scalar values, matching log4cplus's rightmost-field convention.
    pub fn parse(pattern: &str) -> Result<Self, LayoutError> {
        if pattern.len() > MAX_PATTERN_BYTES {
            return Err(invalid("pattern exceeds 16 KiB"));
        }
        let chars: Vec<char> = pattern.chars().collect();
        let mut pieces = Vec::new();
        let mut literal = String::new();
        let mut cursor = 0;
        while cursor < chars.len() {
            let character = chars[cursor];
            cursor += 1;
            if character != '%' {
                literal.push(character);
                continue;
            }
            if chars.get(cursor) == Some(&'%') {
                literal.push('%');
                cursor += 1;
                continue;
            }
            if !literal.is_empty() {
                pieces.push(Piece::Literal(std::mem::take(&mut literal)));
            }
            let left_align = chars.get(cursor) == Some(&'-');
            if left_align {
                cursor += 1;
            }
            let minimum = read_number(&chars, &mut cursor)?.unwrap_or(0);
            let maximum = if chars.get(cursor) == Some(&'.') {
                cursor += 1;
                Some(
                    read_number(&chars, &mut cursor)?
                        .ok_or_else(|| invalid("missing maximum width"))?,
                )
            } else {
                None
            };
            let conversion = *chars
                .get(cursor)
                .ok_or_else(|| invalid("unfinished conversion"))?;
            cursor += 1;
            let option = if chars.get(cursor) == Some(&'{') {
                cursor += 1;
                let start = cursor;
                while chars.get(cursor).is_some_and(|ch| *ch != '}') {
                    cursor += 1;
                }
                if cursor == chars.len() {
                    return Err(invalid("unterminated conversion option"));
                }
                let option: String = chars[start..cursor].iter().collect();
                cursor += 1;
                Some(option)
            } else {
                None
            };
            let field = match (conversion, option.as_deref()) {
                ('m', None) => Field::Message,
                ('p', None) => Field::Level,
                ('c', None) => Field::Category(None),
                ('c', Some(value)) => {
                    let precision = value
                        .parse::<usize>()
                        .map_err(|_| invalid("invalid category precision"))?;
                    if precision == 0 || precision > MAX_WIDTH {
                        return Err(invalid("category precision must be between 1 and 1024"));
                    }
                    Field::Category(Some(precision))
                }
                ('n', None) => Field::Newline,
                ('t', None) => Field::Thread,
                ('T', None) => Field::ThreadId,
                ('h', None) => Field::Hostname,
                ('i', None) => Field::ProcessId,
                ('d', option) => Field::Date(parse_date(option.unwrap_or("ISO8601"))?, false),
                ('D', option) => Field::Date(parse_date(option.unwrap_or("ISO8601"))?, true),
                _ => {
                    return Err(invalid(format!(
                        "conversion %{conversion} with option {option:?}"
                    )));
                }
            };
            pieces.push(Piece::Field {
                field,
                minimum,
                maximum,
                left_align,
            });
        }
        if !literal.is_empty() {
            pieces.push(Piece::Literal(literal));
        }
        Ok(Self { pieces })
    }

    pub fn format(&self, record: &Record<'_>) -> Result<String, LayoutError> {
        self.format_with_context(record, &RecordContext::default())
    }

    pub fn format_with_context(
        &self,
        record: &Record<'_>,
        context: &RecordContext<'_>,
    ) -> Result<String, LayoutError> {
        // Bound inputs before cloning a field for padding/truncation.
        if [
            record.logger.len(),
            record.message.len(),
            record.thread.len(),
            context.hostname.map_or(0, str::len),
            context.thread_id.map_or(0, str::len),
            context.timezone_name.map_or(0, str::len),
        ]
        .into_iter()
        .any(|length| length > MAX_LAYOUT_OUTPUT_BYTES)
        {
            return Err(LayoutError::OutputTooLarge);
        }
        let mut result = String::new();
        for piece in &self.pieces {
            match piece {
                Piece::Literal(text) => push_bounded(&mut result, text)?,
                Piece::Field {
                    field,
                    minimum,
                    maximum,
                    left_align,
                } => {
                    let text = match field {
                        Field::Message => record.message.to_owned(),
                        Field::Level => record.level.to_string(),
                        Field::Category(precision) => {
                            category(record.logger, *precision).to_owned()
                        }
                        Field::Newline => "\n".to_owned(),
                        Field::Thread => record.thread.to_owned(),
                        Field::ThreadId => {
                            required(context.thread_id, "secondary thread identity")?.to_owned()
                        }
                        Field::Hostname => required(context.hostname, "hostname")?
                            .split('.')
                            .next()
                            .unwrap_or("")
                            .to_owned(),
                        Field::ProcessId => context
                            .process_id
                            .ok_or(LayoutError::MissingContext("process ID"))?
                            .to_string(),
                        Field::Date(pattern, local) => {
                            format_date(pattern, record, context, *local)?
                        }
                    };
                    let length = text.chars().count();
                    let text = match maximum {
                        Some(maximum) if length > *maximum => {
                            let start = text
                                .char_indices()
                                .nth(length - maximum)
                                .map_or(text.len(), |(index, _)| index);
                            &text[start..]
                        }
                        _ => &text,
                    };
                    let padding = minimum.saturating_sub(text.chars().count());
                    if !left_align {
                        push_bounded(&mut result, &" ".repeat(padding))?;
                    }
                    push_bounded(&mut result, text)?;
                    if *left_align {
                        push_bounded(&mut result, &" ".repeat(padding))?;
                    }
                }
            }
        }
        Ok(result)
    }
}

fn invalid(message: impl Into<String>) -> LayoutError {
    LayoutError::Invalid(message.into())
}

fn read_number(chars: &[char], cursor: &mut usize) -> Result<Option<usize>, LayoutError> {
    let start = *cursor;
    let mut value = 0_usize;
    while let Some(digit) = chars.get(*cursor).and_then(|ch| ch.to_digit(10)) {
        value = value
            .checked_mul(10)
            .and_then(|value| value.checked_add(digit as usize))
            .ok_or_else(|| invalid("field width overflow"))?;
        if value > MAX_WIDTH {
            return Err(invalid("field width exceeds 1024"));
        }
        *cursor += 1;
    }
    Ok((*cursor != start).then_some(value))
}

fn push_bounded(output: &mut String, text: &str) -> Result<(), LayoutError> {
    if text.len() > MAX_LAYOUT_OUTPUT_BYTES.saturating_sub(output.len()) {
        return Err(LayoutError::OutputTooLarge);
    }
    output.push_str(text);
    Ok(())
}

fn category(logger: &str, precision: Option<usize>) -> &str {
    let Some(precision) = precision else {
        return logger;
    };
    logger
        .rmatch_indices('.')
        .nth(precision - 1)
        .map_or(logger, |(index, _)| &logger[index + 1..])
}

fn parse_date(option: &str) -> Result<Vec<DatePiece>, LayoutError> {
    let pattern = match option {
        "ISO8601" => "%Y-%m-%d %H:%M:%S,%q",
        "ABSOLUTE" => "%H:%M:%S,%q",
        "DATE" => "%d %b %Y %H:%M:%S,%q",
        "" => return Err(invalid("empty date pattern")),
        other => other,
    };
    let mut pieces = Vec::new();
    let mut chars = pattern.chars();
    let mut literal = String::new();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            literal.push(ch);
            continue;
        }
        let conversion = chars
            .next()
            .ok_or_else(|| invalid("unfinished date conversion"))?;
        if conversion == '%' {
            literal.push('%');
            continue;
        }
        if !matches!(
            conversion,
            'Y' | 'y' | 'm' | 'd' | 'H' | 'M' | 'S' | 'q' | 'z' | 'Z' | 'b' | 'a' | 'j'
        ) {
            return Err(invalid(format!("date conversion %{conversion}")));
        }
        if !literal.is_empty() {
            pieces.push(DatePiece::Literal(std::mem::take(&mut literal)));
        }
        pieces.push(DatePiece::Conversion(conversion));
    }
    if !literal.is_empty() {
        pieces.push(DatePiece::Literal(literal));
    }
    Ok(pieces)
}

fn required<'a>(value: Option<&'a str>, field: &'static str) -> Result<&'a str, LayoutError> {
    value
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        .ok_or(LayoutError::MissingContext(field))
}

fn format_date(
    pattern: &[DatePiece],
    record: &Record<'_>,
    context: &RecordContext<'_>,
    local: bool,
) -> Result<String, LayoutError> {
    let nanos = match record.timestamp.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos() as i128,
        Err(error) => -(error.duration().as_nanos() as i128),
    };
    let mut date = OffsetDateTime::from_unix_timestamp_nanos(nanos)
        .map_err(|_| LayoutError::TimestampOutOfRange)?;
    let offset = if local {
        let seconds = context
            .utc_offset_seconds
            .ok_or(LayoutError::MissingContext("local UTC offset"))?;
        if !(-86_399..=86_399).contains(&seconds) {
            return Err(invalid("local UTC offset must be less than 24 hours"));
        }
        UtcOffset::from_whole_seconds(seconds).map_err(|_| invalid("invalid local UTC offset"))?
    } else {
        UtcOffset::UTC
    };
    date = date
        .checked_to_offset(offset)
        .ok_or(LayoutError::TimestampOutOfRange)?;
    let mut output = String::new();
    for piece in pattern {
        let text = match piece {
            DatePiece::Literal(text) => text.clone(),
            DatePiece::Conversion(conversion) => match conversion {
                'Y' => format!("{:04}", date.year()),
                'y' => format!("{:02}", date.year().rem_euclid(100)),
                'm' => format!("{:02}", date.month() as u8),
                'd' => format!("{:02}", date.day()),
                'H' => format!("{:02}", date.hour()),
                'M' => format!("{:02}", date.minute()),
                'S' => format!("{:02}", date.second()),
                'q' => format!("{:03}", date.millisecond()),
                'z' => {
                    let seconds = offset.whole_seconds();
                    format!(
                        "{}{:02}{:02}",
                        if seconds < 0 { '-' } else { '+' },
                        seconds.unsigned_abs() / 3600,
                        seconds.unsigned_abs() % 3600 / 60
                    )
                }
                'Z' if local => required(context.timezone_name, "local timezone name")?.to_owned(),
                'Z' => "UTC".into(),
                'b' => [
                    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov",
                    "Dec",
                ][date.month() as usize - 1]
                    .into(),
                'a' => ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                    [date.weekday().number_days_from_monday() as usize]
                    .into(),
                'j' => format!("{:03}", date.ordinal()),
                _ => unreachable!("validated date pattern"),
            },
        };
        push_bounded(&mut output, &text)?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LogLevel;
    use std::time::Duration;

    fn record() -> Record<'static> {
        Record {
            level: LogLevel::WARN,
            logger: "director.camera.front",
            message: "hello 世界",
            timestamp: UNIX_EPOCH + Duration::from_millis(123),
            thread: "worker-1",
        }
    }

    #[test]
    fn conversions_and_literal_percent_have_independent_expected_output() {
        let layout = PatternLayout::parse("%% %-5p %c{2} [%t]: %m%n").unwrap();
        assert_eq!(
            layout.format(&record()).unwrap(),
            "% WARN  camera.front [worker-1]: hello 世界\n"
        );
        assert_eq!(
            PatternLayout::parse("%c{99}")
                .unwrap()
                .format(&record())
                .unwrap(),
            "director.camera.front"
        );
    }

    #[test]
    fn widths_truncate_from_left_on_unicode_boundaries() {
        let mut value = record();
        value.message = "aé世界";
        assert_eq!(
            PatternLayout::parse("[%6.3m][%-6.3m][%.0m]")
                .unwrap()
                .format(&value)
                .unwrap(),
            "[   é世界][é世界   ][]"
        );
    }

    #[test]
    fn dates_are_deterministic_utc_and_handle_pre_epoch_timestamps() {
        let layout = PatternLayout::parse(
            "%d|%d{ABSOLUTE}|%d{DATE}|%d{%Y-%m-%dT%H:%M:%S.%q %Z %z %a %j %%}",
        )
        .unwrap();
        assert_eq!(
            layout.format(&record()).unwrap(),
            "1970-01-01 00:00:00,123|00:00:00,123|01 Jan 1970 00:00:00,123|1970-01-01T00:00:00.123 UTC +0000 Thu 001 %"
        );
        let mut value = record();
        value.timestamp = UNIX_EPOCH - Duration::from_millis(1);
        assert_eq!(
            PatternLayout::parse("%d").unwrap().format(&value).unwrap(),
            "1969-12-31 23:59:59,999"
        );
    }

    #[test]
    fn unsupported_and_unfinished_patterns_fail_explicitly() {
        for pattern in [
            "%",
            "%-",
            "%.p",
            "%100000p",
            "%c{0}",
            "%c{many}",
            "%c{2",
            "%m{option}",
            "%x",
            "%d{}",
            "%d{%K}",
            "%d{%}",
        ] {
            assert!(PatternLayout::parse(pattern).is_err(), "{pattern}");
        }
        assert!(PatternLayout::parse(&"x".repeat(MAX_PATTERN_BYTES + 1)).is_err());
    }

    #[test]
    fn repeated_fields_cannot_expand_past_the_output_bound() {
        let message = "x".repeat(MAX_LAYOUT_OUTPUT_BYTES / 2 + 1);
        let mut value = record();
        value.message = &message;
        assert!(matches!(
            PatternLayout::parse("%m%m").unwrap().format(&value),
            Err(LayoutError::OutputTooLarge)
        ));
    }
}
