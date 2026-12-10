use mlua::{Lua, Table};
use quick_xml::{
    Reader,
    escape::{resolve_predefined_entity, unescape_with},
    events::{BytesStart, Event},
};
use std::collections::BTreeMap;

#[derive(Default)]
struct Node {
    name: String,
    value: Option<String>,
    pending: String,
    attributes: BTreeMap<String, String>,
    children: Vec<Node>,
}
impl Node {
    fn flush(&mut self) {
        if self.value.is_none()
            && !self
                .pending
                .chars()
                .all(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
        {
            self.value = Some(std::mem::take(&mut self.pending));
        }
        self.pending.clear();
    }
    fn into_lua(self, lua: &Lua) -> mlua::Result<Table> {
        let table = lua.create_table()?;
        table.raw_set("Name", self.name)?;
        table.raw_set("Value", self.value.unwrap_or_default())?;
        let attributes = lua.create_table()?;
        for (name, value) in self.attributes {
            attributes.raw_set(name, value)?;
        }
        table.raw_set("Attributes", attributes)?;
        let children = lua.create_table()?;
        for (index, child) in self.children.into_iter().enumerate() {
            children.raw_set(index + 1, child.into_lua(lua)?)?;
        }
        table.raw_set("ChildNodes", children)?;
        Ok(table)
    }
}

fn unescape_attribute(raw: &str) -> Result<String, String> {
    // Pugixml parse_wconv_attribute normalizes literal XML whitespace before
    // reference expansion; numeric references to whitespace stay intact.
    let normalized: String = raw
        .replace("\r\n", "\n")
        .chars()
        .map(|c| {
            if matches!(c, '\t' | '\r' | '\n') {
                ' '
            } else {
                c
            }
        })
        .collect();
    let unknown: BTreeMap<String, String> = normalized
        .split('&')
        .skip(1)
        .filter_map(|rest| rest.split_once(';').map(|(name, _)| name))
        .filter(|name| !name.starts_with('#') && resolve_predefined_entity(name).is_none())
        .map(|name| (name.to_owned(), format!("&{name};")))
        .collect();
    unescape_with(&normalized, |name| {
        resolve_predefined_entity(name).or_else(|| unknown.get(name).map(String::as_str))
    })
    .map(|s| s.into_owned())
    .map_err(|e| e.to_string())
}
fn start(event: &BytesStart<'_>) -> Result<Node, String> {
    let name = std::str::from_utf8(event.name().as_ref())
        .map_err(|e| e.to_string())?
        .to_owned();
    let mut node = Node {
        name,
        ..Node::default()
    };
    for attribute in event.attributes() {
        let attribute = attribute.map_err(|e| e.to_string())?;
        if node.attributes.len() >= 4096 {
            return Err("XML attribute limit exceeded".into());
        }
        let name = std::str::from_utf8(attribute.key.as_ref())
            .map_err(|e| e.to_string())?
            .to_owned();
        let value = std::str::from_utf8(&attribute.value).map_err(|e| e.to_string())?;
        node.attributes.insert(name, unescape_attribute(value)?);
    }
    Ok(node)
}

pub(crate) fn parse(lua: &Lua, source: &str) -> mlua::Result<Table> {
    let parsed = (|| -> Result<Node, String> {
        let mut reader = Reader::from_str(source);
        let mut stack: Vec<Node> = Vec::new();
        let mut root = None;
        let mut count = 0;
        loop {
            match reader.read_event().map_err(|e| e.to_string())? {
                Event::Start(event) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.flush();
                    }
                    count += 1;
                    if count > 4096 || stack.len() >= 64 {
                        return Err("XML node/depth limit exceeded".into());
                    }
                    stack.push(start(&event)?);
                }
                Event::Empty(event) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.flush();
                    }
                    count += 1;
                    if count > 4096 || stack.len() >= 64 {
                        return Err("XML node/depth limit exceeded".into());
                    }
                    let node = start(&event)?;
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else if root.is_none() {
                        root = Some(node);
                    }
                }
                Event::End(_) => {
                    let mut node = stack.pop().ok_or("unexpected XML end tag")?;
                    node.flush();
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    } else if root.is_none() {
                        root = Some(node);
                    }
                }
                Event::Text(event) => {
                    if let Some(parent) = stack.last_mut()
                        && parent.value.is_none()
                    {
                        parent
                            .pending
                            .push_str(&event.xml10_content().map_err(|e| e.to_string())?);
                    }
                }
                Event::GeneralRef(event) => {
                    if let Some(parent) = stack.last_mut()
                        && parent.value.is_none()
                    {
                        if let Some(ch) = event.resolve_char_ref().map_err(|e| e.to_string())? {
                            parent.pending.push(ch);
                        } else {
                            let name = event.decode().map_err(|e| e.to_string())?;
                            match resolve_predefined_entity(&name) {
                                Some(value) => parent.pending.push_str(value),
                                None => {
                                    parent.pending.push('&');
                                    parent.pending.push_str(&name);
                                    parent.pending.push(';');
                                }
                            }
                        }
                    }
                }
                Event::CData(event) => {
                    if let Some(parent) = stack.last_mut() {
                        parent.flush();
                        if parent.value.is_none() {
                            parent.value = Some(
                                event
                                    .xml10_content()
                                    .map_err(|e| e.to_string())?
                                    .into_owned(),
                            );
                        }
                    }
                }
                Event::Eof => {
                    if !stack.is_empty() {
                        return Err("unclosed XML element".into());
                    }
                    break;
                }
                _ => {
                    if let Some(parent) = stack.last_mut() {
                        parent.flush();
                    }
                }
            }
        }
        root.ok_or("XML document has no root element".into())
    })()
    .map_err(mlua::Error::RuntimeError)?;
    parsed.into_lua(lua)
}
