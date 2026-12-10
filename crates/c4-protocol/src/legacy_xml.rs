//! Bounded XML tokenization with the observed pugixml 0x74 parse policies.
//! DTD declarations are ignored; external entities are never resolved.
use crate::MessageError;
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};

#[derive(Clone, Debug)]
pub(crate) enum Content {
    Text(String),
    CData(String),
    Element(Element),
}
#[derive(Clone, Debug)]
pub(crate) struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Content>,
}

impl Element {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
    pub fn first_text(&self) -> Option<&str> {
        self.children.iter().find_map(|c| match c {
            Content::Text(v) | Content::CData(v) => Some(v.as_str()),
            _ => None,
        })
    }
    pub fn inner_xml(&self, limit: usize) -> Result<String, MessageError> {
        let mut output = String::new();
        for child in &self.children {
            render(child, &mut output, limit)?;
        }
        Ok(output)
    }
}

fn normalize_eol(value: &str) -> String {
    value.replace("\r\n", "\n").replace('\r', "\n")
}

fn entities(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';') else {
            out.push_str(rest);
            return out;
        };
        let entity = &rest[1..end];
        let resolved = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|s| u32::from_str_radix(s, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|s| s.parse().ok()))
                .and_then(char::from_u32),
        };
        if let Some(c) = resolved {
            if c == '\0' {
                return out;
            }
            out.push(c);
        } else {
            out.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn element(start: &BytesStart<'_>) -> Result<Element, MessageError> {
    let name = std::str::from_utf8(start.name().as_ref())?.to_owned();
    let mut attributes = vec![];
    for attribute in start.attributes().with_checks(false) {
        let attribute = attribute.map_err(|e| MessageError::Syntax(e.to_string()))?;
        let name = std::str::from_utf8(attribute.key.as_ref())?.to_owned();
        if attributes.iter().any(|(key, _)| key == &name) {
            continue;
        }
        let raw = normalize_eol(std::str::from_utf8(attribute.value.as_ref())?)
            .replace(['\n', '\t'], " ");
        attributes.push((name, entities(&raw)));
    }
    Ok(Element {
        name,
        attributes,
        children: vec![],
    })
}

fn append(content: Content, stack: &mut [Element], roots: &mut Vec<Content>) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(content);
    } else {
        roots.push(content);
    }
}
fn flush(
    raw: &mut String,
    stack: &mut [Element],
    roots: &mut Vec<Content>,
    nodes: &mut usize,
) -> Result<(), MessageError> {
    if !raw.is_empty()
        && !raw
            .bytes()
            .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
    {
        *nodes += 1;
        if *nodes > 100_000 {
            return Err(MessageError::Syntax("XML node limit exceeded".into()));
        }
        append(Content::Text(entities(&normalize_eol(raw))), stack, roots);
    }
    raw.clear();
    Ok(())
}

pub(crate) fn parse(xml: &str) -> Result<Vec<Content>, MessageError> {
    if xml.contains('\0') {
        return Err(MessageError::Syntax("embedded NUL".into()));
    }
    let mut reader = Reader::from_str(xml);
    reader.config_mut().allow_dangling_amp = true;
    let mut stack: Vec<Element> = vec![];
    let mut roots = vec![];
    let mut raw = String::new();
    let mut nodes = 0usize;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| MessageError::Syntax(e.to_string()))?;
        match event {
            Event::Text(value) => raw.push_str(std::str::from_utf8(value.as_ref())?),
            Event::GeneralRef(value) => {
                raw.push('&');
                raw.push_str(std::str::from_utf8(value.as_ref())?);
                raw.push(';');
            }
            Event::Start(value) => {
                flush(&mut raw, &mut stack, &mut roots, &mut nodes)?;
                nodes += 1;
                if nodes > 100_000 {
                    return Err(MessageError::Syntax("XML node limit exceeded".into()));
                }
                if stack.len() >= 64 {
                    return Err(MessageError::TooDeep(64));
                }
                stack.push(element(&value)?);
            }
            Event::Empty(value) => {
                flush(&mut raw, &mut stack, &mut roots, &mut nodes)?;
                nodes += 1;
                if nodes > 100_000 {
                    return Err(MessageError::Syntax("XML node limit exceeded".into()));
                }
                if stack.len() >= 64 {
                    return Err(MessageError::TooDeep(64));
                }
                append(Content::Element(element(&value)?), &mut stack, &mut roots);
            }
            Event::End(value) => {
                flush(&mut raw, &mut stack, &mut roots, &mut nodes)?;
                let child = stack
                    .pop()
                    .ok_or_else(|| MessageError::Syntax("unmatched XML closing tag".into()))?;
                if child.name.as_bytes() != value.name().as_ref() {
                    return Err(MessageError::Syntax("mismatched XML closing tag".into()));
                }
                append(Content::Element(child), &mut stack, &mut roots);
            }
            Event::CData(value) => {
                flush(&mut raw, &mut stack, &mut roots, &mut nodes)?;
                nodes += 1;
                if nodes > 100_000 {
                    return Err(MessageError::Syntax("XML node limit exceeded".into()));
                }
                append(
                    Content::CData(normalize_eol(std::str::from_utf8(value.as_ref())?)),
                    &mut stack,
                    &mut roots,
                );
            }
            Event::Eof => {
                flush(&mut raw, &mut stack, &mut roots, &mut nodes)?;
                break;
            }
            Event::Comment(_) | Event::PI(_) | Event::Decl(_) | Event::DocType(_) => {
                flush(&mut raw, &mut stack, &mut roots, &mut nodes)?
            }
        }
    }
    if !stack.is_empty() {
        return Err(MessageError::Syntax("unclosed XML element".into()));
    }
    Ok(roots)
}

pub(crate) fn push(out: &mut String, value: &str, limit: usize) -> Result<(), MessageError> {
    if value.len() > limit.saturating_sub(out.len()) {
        return Err(MessageError::TooLarge(limit));
    }
    out.push_str(value);
    Ok(())
}
pub(crate) fn escaped(
    value: &str,
    out: &mut String,
    limit: usize,
    attribute: bool,
) -> Result<(), MessageError> {
    for c in value.chars() {
        let mut bytes = [0; 4];
        let text = match c {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' if attribute => "&quot;",
            '\n' if attribute => "&#10;",
            '\r' if attribute => "&#13;",
            '\t' | '\n' | '\r' => c.encode_utf8(&mut bytes),
            c if c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}' => c.encode_utf8(&mut bytes),
            _ => return Err(MessageError::InvalidCharacter),
        };
        push(out, text, limit)?;
    }
    Ok(())
}
fn render(content: &Content, out: &mut String, limit: usize) -> Result<(), MessageError> {
    match content {
        Content::Text(value) => escaped(value, out, limit, false),
        Content::CData(value) => {
            push(out, "<![CDATA[", limit)?;
            push(out, value, limit)?;
            push(out, "]]>", limit)
        }
        Content::Element(element) => {
            push(out, "<", limit)?;
            push(out, &element.name, limit)?;
            for (name, value) in &element.attributes {
                push(out, " ", limit)?;
                push(out, name, limit)?;
                push(out, "=\"", limit)?;
                escaped(value, out, limit, true)?;
                push(out, "\"", limit)?;
            }
            if element.children.is_empty() {
                push(out, "/>", limit)?;
            } else {
                push(out, ">", limit)?;
                for child in &element.children {
                    render(child, out, limit)?;
                }
                push(out, "</", limit)?;
                push(out, &element.name, limit)?;
                push(out, ">", limit)?;
            }
            Ok(())
        }
    }
}

pub(crate) fn normalized_fragment(value: &str, limit: usize) -> Result<String, MessageError> {
    if value.len() > limit {
        return Err(MessageError::TooLarge(limit));
    }
    let wrapped = format!("<fragment>{value}</fragment>");
    let roots = parse(&wrapped)?;
    match roots.first() {
        Some(Content::Element(element)) => element.inner_xml(limit),
        _ => Err(MessageError::Syntax("invalid XML fragment".into())),
    }
}
