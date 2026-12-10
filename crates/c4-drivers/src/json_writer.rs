use serde_json::Value;

struct Writer {
    output: String,
    max_bytes: usize,
    formatted: bool,
}

impl Writer {
    fn push(&mut self, text: &str) -> Result<(), String> {
        if text.len() > self.max_bytes.saturating_sub(self.output.len()) {
            return Err("JSON byte limit exceeded".into());
        }
        self.output.push_str(text);
        Ok(())
    }

    fn line(&mut self, depth: usize) -> Result<(), String> {
        self.push("\n")?;
        for _ in 0..depth {
            self.push("   ")?;
        }
        Ok(())
    }

    fn quoted(&mut self, text: &str) -> Result<(), String> {
        self.push("\"")?;
        for ch in text.chars() {
            match ch {
                '"' => self.push("\\\"")?,
                '\\' => self.push("\\\\")?,
                '\u{08}' => self.push("\\b")?,
                '\u{0c}' => self.push("\\f")?,
                '\n' => self.push("\\n")?,
                '\r' => self.push("\\r")?,
                '\t' => self.push("\\t")?,
                ch if !(' '..='\u{7f}').contains(&ch) => {
                    for unit in ch.encode_utf16(&mut [0; 2]) {
                        self.push(&format!("\\u{unit:04x}"))?;
                    }
                }
                ch => self.push(ch.encode_utf8(&mut [0; 4]))?,
            }
        }
        self.push("\"")
    }

    fn value(&mut self, value: &Value, depth: usize) -> Result<(), String> {
        match value {
            Value::Null => self.push("null"),
            Value::Bool(true) => self.push("true"),
            Value::Bool(false) => self.push("false"),
            Value::String(text) => self.quoted(text),
            Value::Number(number) => {
                if let Some(integer) = number.as_i64() {
                    self.push(&integer.to_string())
                } else if let Some(integer) = number.as_u64() {
                    self.push(&integer.to_string())
                } else {
                    self.push(&general_17(number.as_f64().ok_or("invalid JSON number")?))
                }
            }
            Value::Array(values) => {
                self.push("[")?;
                for (index, value) in values.iter().enumerate() {
                    if index != 0 {
                        self.push(",")?;
                    }
                    if self.formatted {
                        self.line(depth + 1)?;
                    }
                    self.value(value, depth + 1)?;
                }
                if self.formatted && !values.is_empty() {
                    self.line(depth)?;
                }
                self.push("]")
            }
            Value::Object(values) => {
                self.push("{")?;
                for (index, (key, value)) in values.iter().enumerate() {
                    if index != 0 {
                        self.push(",")?;
                    }
                    if self.formatted {
                        self.line(depth + 1)?;
                    }
                    self.quoted(key)?;
                    self.push(if self.formatted { " : " } else { ":" })?;
                    let nonempty_container = match value {
                        Value::Array(values) => !values.is_empty(),
                        Value::Object(values) => !values.is_empty(),
                        _ => false,
                    };
                    if self.formatted && nonempty_container {
                        self.line(depth + 1)?;
                    }
                    self.value(value, depth + 1)?;
                }
                if self.formatted && !values.is_empty() {
                    self.line(depth)?;
                }
                self.push("}")
            }
        }
    }
}

/// Locale-independent counterpart of the observed `%.17g` numeric output.
/// Rust's scientific precision counts fractional digits, so sixteen gives
/// seventeen significant digits before the general-format notation decision.
fn general_17(value: f64) -> String {
    let scientific = format!("{value:.16e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap();
    let exponent: i32 = exponent.parse().unwrap();
    let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
    if !(-4..17).contains(&exponent) {
        return format!("{mantissa}e{exponent:+03}");
    }
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(mantissa) => ("-", mantissa),
        None => ("", mantissa),
    };
    let digits = mantissa.replace('.', "");
    let decimal = exponent + 1;
    if decimal <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-decimal) as usize))
    } else if decimal as usize >= digits.len() {
        format!(
            "{sign}{digits}{}",
            "0".repeat(decimal as usize - digits.len())
        )
    } else {
        let (left, right) = digits.split_at(decimal as usize);
        format!("{sign}{left}.{right}")
    }
}

pub(crate) fn render(value: &Value, formatted: bool, max_bytes: usize) -> Result<String, String> {
    let mut writer = Writer {
        output: String::new(),
        max_bytes,
        formatted,
    };
    writer.value(value, 0)?;
    Ok(writer.output)
}

#[cfg(test)]
mod tests {
    use super::render;

    #[test]
    fn formatting_expansion_obeys_the_output_cap() {
        let value = serde_json::json!({"é": ["日", "😀"]});
        let expected = "{\"\\u00e9\":[\"\\u65e5\",\"\\ud83d\\ude00\"]}";
        assert_eq!(render(&value, false, expected.len()).unwrap(), expected);
        assert!(render(&value, false, expected.len() - 1).is_err());
    }
}
