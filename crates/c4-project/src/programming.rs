//! Nonexecuting programming XML decoding and candidate event-local link audits.
//! Exact source is retained separately from the parsed tree. Audits deliberately
//! exclude XML, names, parameters, parser-error excerpts, and property values.

use crate::{CodeItem, Error, Project, Result};
use roxmltree::{Document, Node, NodeType, ParsingOptions};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug)]
pub struct ProgrammingLimits {
    pub max_rows: usize,
    pub max_xml_bytes_per_row: usize,
    pub max_total_xml_bytes: usize,
    pub max_xml_nodes: u32,
    pub max_ast_bytes: usize,
    pub max_depth: usize,
    pub max_diagnostics: usize,
}

impl Default for ProgrammingLimits {
    fn default() -> Self {
        Self {
            max_rows: 1_000_000,
            max_xml_bytes_per_row: 2 * 1024 * 1024,
            max_total_xml_bytes: 64 * 1024 * 1024,
            max_xml_nodes: 1_000_000,
            max_ast_bytes: 128 * 1024 * 1024,
            max_depth: 64,
            max_diagnostics: 100_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SourceRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct XmlAttribute {
    /// Qualified source spelling, including an unfamiliar prefix if present.
    pub name: String,
    pub namespace: Option<String>,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct XmlNamespace {
    pub prefix: Option<String>,
    pub uri: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct XmlElement {
    pub name: String,
    pub namespace: Option<String>,
    pub attributes: Vec<XmlAttribute>,
    pub namespaces: Vec<XmlNamespace>,
    pub children: Vec<XmlContent>,
    /// Byte offsets into ProgrammingEntry::source; exact lexical spelling,
    /// CDATA, entity references, and comments remain available there.
    pub source_range: SourceRange,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum XmlContent {
    Element {
        element: XmlElement,
    },
    Text {
        value: String,
        source_range: SourceRange,
    },
    Comment {
        value: String,
        source_range: SourceRange,
    },
    ProcessingInstruction {
        target: String,
        value: Option<String>,
        source_range: SourceRange,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgrammingForm {
    Empty,
    CommandNestedParameters,
    CommandDirectParameter,
    ConditionalName,
    ConditionalNestedParameters,
    ConditionalOperatorParameters,
    ConditionalDirectParameter,
    UnknownXml,
    MalformedXml,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProgrammingEntry {
    pub row_id: i64,
    pub event_id: i64,
    pub code_item_id: i64,
    pub parent_id: i64,
    pub position: i64,
    pub code_type: i64,
    pub enabled: Option<i64>,
    /// Contains private project data. Only the deliberate decoder returns it.
    /// SQL NULL and an empty source string remain distinct.
    pub source: Option<String>,
    pub form: ProgrammingForm,
    pub tree: Option<XmlElement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgrammingDiagnosticKind {
    MissingEvent,
    DuplicateEventLocalId,
    MissingCandidateParent,
    AmbiguousCandidateParent,
    CandidateParentCycle,
    EqualSiblingPosition,
    MalformedXml,
    UnknownXmlForm,
    UnknownCodeType,
    CodeTypeXmlMismatch,
    UnobservedValueType,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProgrammingDiagnostic {
    pub kind: ProgrammingDiagnosticKind,
    pub event_id: i64,
    pub row_ids: Vec<i64>,
    pub code_item_id: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProgrammingAudit {
    pub total_rows: usize,
    pub disabled_rows: usize,
    pub null_source_rows: usize,
    pub xml_rows: usize,
    pub xml_nodes: u32,
    pub forms: BTreeMap<ProgrammingForm, usize>,
    pub code_types: BTreeMap<i64, usize>,
    pub candidate_parent_links: usize,
    pub resolved_candidate_parent_links: usize,
    pub diagnostics: Vec<ProgrammingDiagnostic>,
    /// Always false: structural auditing does not validate execution semantics.
    pub execution_semantics_verified: bool,
}

struct Budget {
    limits: ProgrammingLimits,
    source_bytes: usize,
    xml_nodes: u32,
    ast_bytes: usize,
}

impl Budget {
    fn new(limits: ProgrammingLimits, rows: usize) -> Result<Self> {
        if rows > limits.max_rows {
            return Err(Error::Limit {
                kind: "programming rows",
                limit: limits.max_rows,
            });
        }
        // Recursion in the owned XML tree is capped even if a caller supplies
        // an unreasonably large depth configuration.
        if limits.max_depth > 128 {
            return Err(Error::Invalid(
                "programming max_depth must not exceed 128".into(),
            ));
        }
        Ok(Self {
            limits,
            source_bytes: 0,
            xml_nodes: 0,
            ast_bytes: 0,
        })
    }
    fn source(&mut self, bytes: usize) -> Result<()> {
        if bytes > self.limits.max_xml_bytes_per_row {
            return Err(Error::Limit {
                kind: "programming XML bytes per row",
                limit: self.limits.max_xml_bytes_per_row,
            });
        }
        self.source_bytes = self.source_bytes.checked_add(bytes).ok_or(Error::Limit {
            kind: "total programming XML bytes",
            limit: self.limits.max_total_xml_bytes,
        })?;
        if self.source_bytes > self.limits.max_total_xml_bytes {
            return Err(Error::Limit {
                kind: "total programming XML bytes",
                limit: self.limits.max_total_xml_bytes,
            });
        }
        Ok(())
    }
    fn own(&mut self, bytes: usize) -> Result<()> {
        self.ast_bytes = self.ast_bytes.checked_add(bytes).ok_or(Error::Limit {
            kind: "programming AST bytes",
            limit: self.limits.max_ast_bytes,
        })?;
        if self.ast_bytes > self.limits.max_ast_bytes {
            return Err(Error::Limit {
                kind: "programming AST bytes",
                limit: self.limits.max_ast_bytes,
            });
        }
        Ok(())
    }
}

impl Project {
    pub fn audit_programming(&self) -> Result<ProgrammingAudit> {
        self.audit_programming_with_limits(ProgrammingLimits::default())
    }

    pub fn audit_programming_with_limits(
        &self,
        limits: ProgrammingLimits,
    ) -> Result<ProgrammingAudit> {
        let mut budget = Budget::new(limits, self.code_items.len())?;
        let mut audit = ProgrammingAudit {
            total_rows: self.code_items.len(),
            ..Default::default()
        };
        audit_links(self, limits, &mut audit)?;
        for row in &self.code_items {
            if row.enabled == Some(0) {
                audit.disabled_rows += 1;
            }
            if row.cmdcond.is_none() {
                audit.null_source_rows += 1;
            }
            *audit.code_types.entry(row.code_type).or_default() += 1;
            let entry = decode_entry(row, &mut budget)?;
            *audit.forms.entry(entry.form).or_default() += 1;
            if entry.tree.is_some() {
                audit.xml_rows += 1;
            }
            let kind = match entry.form {
                ProgrammingForm::MalformedXml => Some(ProgrammingDiagnosticKind::MalformedXml),
                ProgrammingForm::UnknownXml => Some(ProgrammingDiagnosticKind::UnknownXmlForm),
                _ => None,
            };
            if let Some(kind) = kind {
                diagnostic(
                    &mut audit,
                    limits,
                    kind,
                    row.event_id,
                    vec![row.id],
                    Some(row.code_item_id),
                )?;
            }
            if ![1, 2, 4, 6].contains(&row.code_type) {
                diagnostic(
                    &mut audit,
                    limits,
                    ProgrammingDiagnosticKind::UnknownCodeType,
                    row.event_id,
                    vec![row.id],
                    Some(row.code_item_id),
                )?;
            }
            if let Some(tree) = &entry.tree {
                let command_form = matches!(
                    entry.form,
                    ProgrammingForm::CommandNestedParameters
                        | ProgrammingForm::CommandDirectParameter
                );
                let condition_form = matches!(
                    entry.form,
                    ProgrammingForm::ConditionalName
                        | ProgrammingForm::ConditionalNestedParameters
                        | ProgrammingForm::ConditionalOperatorParameters
                        | ProgrammingForm::ConditionalDirectParameter
                );
                if (command_form && row.code_type != 1) || (condition_form && row.code_type != 2) {
                    diagnostic(
                        &mut audit,
                        limits,
                        ProgrammingDiagnosticKind::CodeTypeXmlMismatch,
                        row.event_id,
                        vec![row.id],
                        Some(row.code_item_id),
                    )?;
                }
                if has_unobserved_value_type(tree) {
                    diagnostic(
                        &mut audit,
                        limits,
                        ProgrammingDiagnosticKind::UnobservedValueType,
                        row.event_id,
                        vec![row.id],
                        Some(row.code_item_id),
                    )?;
                }
            }
        }
        audit.xml_nodes = budget.xml_nodes;
        Ok(audit)
    }

    /// Deliberate access to the full nonexecuting AST and private original XML.
    /// A malformed row remains represented with its exact source and form
    /// MalformedXml. Resource-limit failures return no partial result.
    pub fn decode_programming(&self, limits: ProgrammingLimits) -> Result<Vec<ProgrammingEntry>> {
        let mut budget = Budget::new(limits, self.code_items.len())?;
        self.code_items
            .iter()
            .map(|row| decode_entry(row, &mut budget))
            .collect()
    }
}

fn decode_entry(row: &CodeItem, budget: &mut Budget) -> Result<ProgrammingEntry> {
    let source = row.cmdcond.as_deref().unwrap_or("");
    budget.source(source.len())?;
    let (form, tree) = if source.is_empty() {
        (ProgrammingForm::Empty, None)
    } else {
        let remaining = budget.limits.max_xml_nodes.saturating_sub(budget.xml_nodes);
        let document = Document::parse_with_options(
            source,
            ParsingOptions {
                nodes_limit: remaining,
                allow_dtd: false,
                ..Default::default()
            },
        );
        match document {
            Ok(document) => {
                // Check every descendant, including comments/text. Depth is
                // checked before recursively materializing the owned tree.
                for node in document.descendants() {
                    if node.ancestors().take(budget.limits.max_depth + 2).count()
                        > budget.limits.max_depth + 1
                    {
                        return Err(Error::Limit {
                            kind: "programming XML depth",
                            limit: budget.limits.max_depth,
                        });
                    }
                }
                let count = document.descendants().count() as u32;
                budget.xml_nodes = budget.xml_nodes.checked_add(count).ok_or(Error::Limit {
                    kind: "programming XML nodes",
                    limit: budget.limits.max_xml_nodes as usize,
                })?;
                if budget.xml_nodes > budget.limits.max_xml_nodes {
                    return Err(Error::Limit {
                        kind: "programming XML nodes",
                        limit: budget.limits.max_xml_nodes as usize,
                    });
                }
                let tree = own_element(document.root_element(), source, budget)?;
                (classify(&tree), Some(tree))
            }
            Err(roxmltree::Error::NodesLimitReached) => {
                return Err(Error::Limit {
                    kind: "programming XML nodes",
                    limit: budget.limits.max_xml_nodes as usize,
                });
            }
            // Parser errors can contain private values. Only the form is kept;
            // the deliberate decoder still retains the exact original source.
            Err(_) => (ProgrammingForm::MalformedXml, None),
        }
    };
    budget.own(source.len() + std::mem::size_of::<ProgrammingEntry>())?;
    Ok(ProgrammingEntry {
        row_id: row.id,
        event_id: row.event_id,
        code_item_id: row.code_item_id,
        parent_id: row.parent_id,
        position: row.position,
        code_type: row.code_type,
        enabled: row.enabled,
        source: row.cmdcond.clone(),
        form,
        tree,
    })
}

fn own_element(node: Node<'_, '_>, source: &str, budget: &mut Budget) -> Result<XmlElement> {
    let range = node.range();
    let name = source[range.start + 1..range.end]
        .split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .next()
        .unwrap_or("");
    budget.own(
        std::mem::size_of::<XmlElement>()
            + name.len()
            + node.tag_name().namespace().map_or(0, str::len),
    )?;
    let mut attributes = Vec::new();
    for attribute in node.attributes() {
        let name = &source[attribute.range_qname()];
        budget.own(
            std::mem::size_of::<XmlAttribute>()
                + name.len()
                + attribute.namespace().map_or(0, str::len)
                + attribute.value().len(),
        )?;
        attributes.push(XmlAttribute {
            name: name.to_owned(),
            namespace: attribute.namespace().map(str::to_owned),
            value: attribute.value().to_owned(),
        });
    }
    let mut namespaces = Vec::new();
    for namespace in node.namespaces() {
        budget.own(
            std::mem::size_of::<XmlNamespace>()
                + namespace.name().map_or(0, str::len)
                + namespace.uri().len(),
        )?;
        namespaces.push(XmlNamespace {
            prefix: namespace.name().map(str::to_owned),
            uri: namespace.uri().to_owned(),
        });
    }
    let mut children = Vec::new();
    for child in node.children() {
        let range = child.range();
        let source_range = SourceRange {
            start: range.start,
            end: range.end,
        };
        budget.own(std::mem::size_of::<XmlContent>() + child.text().map_or(0, str::len))?;
        let content = match child.node_type() {
            NodeType::Element => Some(XmlContent::Element {
                element: own_element(child, source, budget)?,
            }),
            NodeType::Text => Some(XmlContent::Text {
                value: child.text().unwrap_or("").to_owned(),
                source_range,
            }),
            NodeType::Comment => Some(XmlContent::Comment {
                value: child.text().unwrap_or("").to_owned(),
                source_range,
            }),
            NodeType::PI => {
                if let Some(pi) = child.pi() {
                    budget.own(pi.target.len() + pi.value.map_or(0, str::len))?;
                    Some(XmlContent::ProcessingInstruction {
                        target: pi.target.to_owned(),
                        value: pi.value.map(str::to_owned),
                        source_range,
                    })
                } else {
                    None
                }
            }
            NodeType::Root => None,
        };
        if let Some(content) = content {
            children.push(content);
        }
    }
    Ok(XmlElement {
        name: name.to_owned(),
        namespace: node.tag_name().namespace().map(str::to_owned),
        attributes,
        namespaces,
        children,
        source_range: SourceRange {
            start: range.start,
            end: range.end,
        },
    })
}

fn element_children(tree: &XmlElement) -> impl Iterator<Item = &XmlElement> {
    tree.children.iter().filter_map(|child| match child {
        XmlContent::Element { element } => Some(element),
        _ => None,
    })
}

fn classify(tree: &XmlElement) -> ProgrammingForm {
    if tree.namespace.is_some() {
        return ProgrammingForm::UnknownXml;
    }
    let children: Vec<_> = element_children(tree).collect();
    if children.iter().any(|child| child.namespace.is_some()) {
        return ProgrammingForm::UnknownXml;
    }
    let names: Vec<_> = children.iter().map(|child| child.name.as_str()).collect();
    match (tree.name.as_str(), names.as_slice()) {
        ("devicecommand", ["command", "params"]) => ProgrammingForm::CommandNestedParameters,
        ("devicecommand", ["param"]) => ProgrammingForm::CommandDirectParameter,
        ("deviceconditional", ["name"]) => ProgrammingForm::ConditionalName,
        ("deviceconditional", ["name", "params"]) => ProgrammingForm::ConditionalNestedParameters,
        ("deviceconditional", ["name", "conditional", "params"]) => {
            ProgrammingForm::ConditionalOperatorParameters
        }
        ("deviceconditional", ["param"]) => ProgrammingForm::ConditionalDirectParameter,
        _ => ProgrammingForm::UnknownXml,
    }
}

fn has_unobserved_value_type(tree: &XmlElement) -> bool {
    let relevant = tree.name == "value" || tree.name == "param";
    if relevant
        && tree.attributes.iter().any(|attribute| {
            attribute.name == "type"
                && !["STRING", "INTEGER", "INT", "XML", "int"].contains(&attribute.value.as_str())
        })
    {
        return true;
    }
    element_children(tree).any(has_unobserved_value_type)
}

fn diagnostic(
    audit: &mut ProgrammingAudit,
    limits: ProgrammingLimits,
    kind: ProgrammingDiagnosticKind,
    event_id: i64,
    row_ids: Vec<i64>,
    code_item_id: Option<i64>,
) -> Result<()> {
    if audit.diagnostics.len() >= limits.max_diagnostics {
        return Err(Error::Limit {
            kind: "programming diagnostics",
            limit: limits.max_diagnostics,
        });
    }
    audit.diagnostics.push(ProgrammingDiagnostic {
        kind,
        event_id,
        row_ids,
        code_item_id,
    });
    Ok(())
}

fn audit_links(
    project: &Project,
    limits: ProgrammingLimits,
    audit: &mut ProgrammingAudit,
) -> Result<()> {
    let event_ids: BTreeSet<_> = project.events.iter().map(|event| event.id).collect();
    let mut by_id: BTreeMap<(i64, i64), Vec<&CodeItem>> = BTreeMap::new();
    let mut siblings: BTreeMap<(i64, i64, i64), Vec<i64>> = BTreeMap::new();
    for row in &project.code_items {
        by_id
            .entry((row.event_id, row.code_item_id))
            .or_default()
            .push(row);
        siblings
            .entry((row.event_id, row.parent_id, row.position))
            .or_default()
            .push(row.id);
        if !event_ids.contains(&row.event_id) {
            diagnostic(
                audit,
                limits,
                ProgrammingDiagnosticKind::MissingEvent,
                row.event_id,
                vec![row.id],
                Some(row.code_item_id),
            )?;
        }
    }
    for (&(event_id, code_item_id), rows) in &by_id {
        if rows.len() > 1 {
            diagnostic(
                audit,
                limits,
                ProgrammingDiagnosticKind::DuplicateEventLocalId,
                event_id,
                rows.iter().map(|row| row.id).collect(),
                Some(code_item_id),
            )?;
        }
    }
    for (&(event_id, _, _), rows) in &siblings {
        if rows.len() > 1 {
            diagnostic(
                audit,
                limits,
                ProgrammingDiagnosticKind::EqualSiblingPosition,
                event_id,
                rows.clone(),
                None,
            )?;
        }
    }
    for row in &project.code_items {
        if row.parent_id == 0 {
            continue;
        }
        audit.candidate_parent_links += 1;
        match by_id.get(&(row.event_id, row.parent_id)) {
            None => diagnostic(
                audit,
                limits,
                ProgrammingDiagnosticKind::MissingCandidateParent,
                row.event_id,
                vec![row.id],
                Some(row.parent_id),
            )?,
            Some(parents) if parents.len() > 1 => diagnostic(
                audit,
                limits,
                ProgrammingDiagnosticKind::AmbiguousCandidateParent,
                row.event_id,
                vec![row.id],
                Some(row.parent_id),
            )?,
            Some(_) => audit.resolved_candidate_parent_links += 1,
        }
    }
    // An iterative walk prevents a long candidate parent chain from consuming
    // the Rust call stack. Duplicate keys stop a walk rather than choosing one.
    let mut finished = BTreeSet::new();
    for &key in by_id.keys() {
        if finished.contains(&key) {
            continue;
        }
        let mut path = Vec::new();
        let mut on_path = BTreeMap::new();
        let mut current = key;
        loop {
            if finished.contains(&current) {
                break;
            }
            if let Some(&index) = on_path.get(&current) {
                let row_ids = path[index..]
                    .iter()
                    .filter_map(|key| by_id.get(key))
                    .map(|rows| rows[0].id)
                    .collect();
                diagnostic(
                    audit,
                    limits,
                    ProgrammingDiagnosticKind::CandidateParentCycle,
                    current.0,
                    row_ids,
                    Some(current.1),
                )?;
                break;
            }
            let Some(rows) = by_id.get(&current) else {
                break;
            };
            if rows.len() != 1 {
                break;
            }
            on_path.insert(current, path.len());
            path.push(current);
            if rows[0].parent_id == 0 {
                break;
            }
            current = (current.0, rows[0].parent_id);
        }
        finished.extend(path);
    }
    Ok(())
}
