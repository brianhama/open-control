use c4_project::{
    CodeItem, DatabaseSnapshot, Error, Event, ProgrammingDiagnosticKind as Kind,
    ProgrammingForm as Form, ProgrammingLimits, Project, programming::XmlContent,
};
use std::collections::BTreeMap;

fn row(
    id: i64,
    event: i64,
    local: i64,
    parent: i64,
    position: i64,
    code_type: i64,
    xml: Option<&str>,
) -> CodeItem {
    CodeItem {
        id,
        event_id: event,
        code_item_id: local,
        parent_id: parent,
        position,
        item_id: 1,
        code_type,
        display: Some("PRIVATE DISPLAY".into()),
        cmdcond: xml.map(str::to_owned),
        creator: None,
        creator_state: None,
        enabled: Some(1),
        expr_rank: Some(0),
    }
}

fn synthetic_project(code_items: Vec<CodeItem>) -> Project {
    Project {
        items: vec![],
        bindings: vec![],
        events: vec![
            Event {
                id: 1,
                item_id: 1,
                event_id: 1,
            },
            Event {
                id: 2,
                item_id: 1,
                event_id: 2,
            },
        ],
        code_items,
        snapshot: DatabaseSnapshot {
            user_version: 4,
            application_id: 0,
            schema: vec![],
            tables: BTreeMap::new(),
        },
    }
}

#[test]
fn classifies_all_observed_forms_retains_disabled_and_never_exposes_values_in_audit() {
    let forms = [
        (
            1,
            "<devicecommand owneridtype='agent' owneriditem='SECRET OWNER'><command>SECRET COMMAND</command><params><param><name>SECRET PARAM</name><value type='INTEGER'><static>SECRET VALUE</static></value></param></params></devicecommand>",
            Form::CommandNestedParameters,
        ),
        (
            1,
            "<devicecommand name='=' owneridtype='variable'><param name='value' type='int'>SECRET VALUE</param></devicecommand>",
            Form::CommandDirectParameter,
        ),
        (
            2,
            "<deviceconditional><name>SECRET CONDITION</name></deviceconditional>",
            Form::ConditionalName,
        ),
        (
            2,
            "<deviceconditional><name>SECRET CONDITION</name><params/></deviceconditional>",
            Form::ConditionalNestedParameters,
        ),
        (
            2,
            "<deviceconditional><name>SECRET CONDITION</name><conditional>SECRET OPERATOR</conditional><params/></deviceconditional>",
            Form::ConditionalOperatorParameters,
        ),
        (
            2,
            "<deviceconditional name='==' owneridtype='variable'><param name='value' type='int'>SECRET VALUE</param></deviceconditional>",
            Form::ConditionalDirectParameter,
        ),
    ];
    let mut rows: Vec<_> = forms
        .iter()
        .enumerate()
        .map(|(index, (kind, xml, _))| {
            row(
                index as i64 + 1,
                1,
                index as i64 + 1,
                0,
                index as i64,
                *kind,
                Some(xml),
            )
        })
        .collect();
    rows[0].enabled = Some(0);
    rows.push(row(7, 1, 7, 0, 6, 4, Some("")));
    rows.push(row(8, 1, 8, 0, 7, 6, None));
    let project = synthetic_project(rows);
    let decoded = project
        .decode_programming(ProgrammingLimits::default())
        .unwrap();
    for (entry, (_, xml, form)) in decoded.iter().zip(forms) {
        assert_eq!(entry.form, form);
        assert_eq!(entry.source.as_deref(), Some(xml));
    }
    assert_eq!(decoded[0].enabled, Some(0));
    assert_eq!(decoded[6].source.as_deref(), Some(""));
    assert_eq!(decoded[7].source, None);
    let audit = project.audit_programming().unwrap();
    assert_eq!(audit.total_rows, 8);
    assert_eq!(audit.xml_rows, 6);
    assert_eq!(audit.disabled_rows, 1);
    assert_eq!(audit.null_source_rows, 1);
    assert_eq!(audit.forms[&Form::Empty], 2);
    assert!(audit.diagnostics.is_empty());
    assert!(!audit.execution_semantics_verified);
    let serialized = serde_json::to_string(&audit).unwrap();
    assert!(!serialized.contains("SECRET"));
    assert!(!serialized.contains("PRIVATE"));
}

#[test]
fn unknown_xml_retains_qualified_names_attributes_types_and_exact_source() {
    let xml = "<?before secret?><devicecommand xmlns:f='urn:future' f:flag='SECRET ATTRIBUTE'><command>future</command><!--SECRET COMMENT--><params><param><name>x</name><value type='FUTURE'><f:data><![CDATA[<SECRET DATA>]]></f:data></value></param></params><?inside SECRET PI?></devicecommand>";
    let project = synthetic_project(vec![row(1, 1, 1, 0, 0, 1, Some(xml))]);
    let decoded = project
        .decode_programming(ProgrammingLimits::default())
        .unwrap();
    let entry = &decoded[0];
    assert_eq!(entry.source.as_deref(), Some(xml));
    let root = entry.tree.as_ref().unwrap();
    assert_eq!(root.attributes[0].name, "f:flag");
    assert_eq!(root.attributes[0].namespace.as_deref(), Some("urn:future"));
    assert_eq!(root.attributes[0].value, "SECRET ATTRIBUTE");
    assert!(
        root.children.iter().any(
            |node| matches!(node,XmlContent::Comment { value, .. } if value=="SECRET COMMENT")
        )
    );
    assert!(root.children.iter().any(|node| matches!(node,XmlContent::ProcessingInstruction { value: Some(value), .. } if value=="SECRET PI")));
    assert_eq!(
        &xml[root.source_range.start..root.source_range.end],
        xml.strip_prefix("<?before secret?>").unwrap()
    );
    let audit = project.audit_programming().unwrap();
    assert!(
        audit
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == Kind::UnobservedValueType)
    );
    assert!(!serde_json::to_string(&audit).unwrap().contains("SECRET"));
    let unknown = synthetic_project(vec![row(
        1,
        1,
        1,
        0,
        0,
        999,
        Some("<future new='SECRET'/>"),
    )]);
    let audit = unknown.audit_programming().unwrap();
    assert_eq!(audit.forms[&Form::UnknownXml], 1);
    assert!(
        audit
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == Kind::UnknownCodeType)
    );
}

#[test]
fn candidate_parent_ids_are_event_local_and_equal_positions_are_reported() {
    let project = synthetic_project(vec![
        row(100, 1, 1, 0, 0, 4, Some("")),
        row(200, 2, 1, 0, 0, 4, Some("")),
        row(201, 2, 2, 1, 0, 1, Some("")),
        row(202, 2, 3, 1, 0, 1, Some("")),
        row(101, 1, 2, 3, 0, 1, Some("")), // local 3 exists only in event 2
    ]);
    let audit = project.audit_programming().unwrap();
    assert_eq!(audit.candidate_parent_links, 3);
    assert_eq!(audit.resolved_candidate_parent_links, 2);
    assert!(
        !audit
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == Kind::DuplicateEventLocalId)
    );
    let missing = audit
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.kind == Kind::MissingCandidateParent)
        .unwrap();
    assert_eq!(missing.event_id, 1);
    assert_eq!(missing.row_ids, vec![101]);
    assert_eq!(missing.code_item_id, Some(3));
    let equal = audit
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.kind == Kind::EqualSiblingPosition)
        .unwrap();
    assert_eq!(equal.row_ids, vec![201, 202]);
}

#[test]
fn duplicate_keys_cycles_and_missing_events_do_not_silently_choose_a_parent() {
    let project = synthetic_project(vec![
        row(1, 1, 1, 2, 0, 4, None),
        row(2, 1, 2, 1, 0, 4, None),
        row(3, 2, 1, 0, 0, 4, None),
        row(4, 2, 1, 0, 1, 4, None),
        row(5, 2, 2, 1, 0, 4, None),
        row(6, 99, 1, 0, 0, 4, None),
    ]);
    let audit = project.audit_programming().unwrap();
    for kind in [
        Kind::CandidateParentCycle,
        Kind::DuplicateEventLocalId,
        Kind::AmbiguousCandidateParent,
        Kind::MissingEvent,
    ] {
        assert!(
            audit
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.kind == kind),
            "{kind:?}"
        );
    }
    let cycle = audit
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.kind == Kind::CandidateParentCycle)
        .unwrap();
    assert_eq!(cycle.row_ids, vec![1, 2]);
    assert_eq!(audit.resolved_candidate_parent_links, 2);
}

#[test]
fn malformed_xml_and_doctypes_remain_nonexecuting_and_audit_is_private() {
    let project = synthetic_project(vec![
        row(
            1,
            1,
            1,
            0,
            0,
            1,
            Some("<devicecommand>&SECRET_ENTITY;</devicecommand>"),
        ),
        row(
            2,
            1,
            2,
            0,
            1,
            1,
            Some("<!DOCTYPE x [<!ENTITY SECRET_ENTITY 'SECRET_VALUE'>]><x>&SECRET_ENTITY;</x>"),
        ),
    ]);
    let decoded = project
        .decode_programming(ProgrammingLimits::default())
        .unwrap();
    assert!(
        decoded
            .iter()
            .all(|entry| entry.form == Form::MalformedXml && entry.tree.is_none())
    );
    let audit = project.audit_programming().unwrap();
    assert_eq!(audit.forms[&Form::MalformedXml], 2);
    assert!(!serde_json::to_string(&audit).unwrap().contains("SECRET"));
}

#[test]
fn programming_limits_fail_explicitly_without_partial_results() {
    let project = synthetic_project(vec![row(
        1,
        1,
        1,
        0,
        0,
        1,
        Some("<devicecommand><command>ON</command><params/></devicecommand>"),
    )]);
    for limits in [
        ProgrammingLimits {
            max_rows: 0,
            ..Default::default()
        },
        ProgrammingLimits {
            max_xml_bytes_per_row: 4,
            ..Default::default()
        },
        ProgrammingLimits {
            max_total_xml_bytes: 4,
            ..Default::default()
        },
        ProgrammingLimits {
            max_xml_nodes: 1,
            ..Default::default()
        },
        ProgrammingLimits {
            max_depth: 1,
            ..Default::default()
        },
        ProgrammingLimits {
            max_ast_bytes: 1,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            project.decode_programming(limits),
            Err(Error::Limit { .. })
        ));
        assert!(matches!(
            project.audit_programming_with_limits(limits),
            Err(Error::Limit { .. })
        ));
    }
    let malformed = synthetic_project(vec![row(1, 1, 1, 0, 0, 1, Some("<unknown/>"))]);
    assert!(matches!(
        malformed.audit_programming_with_limits(ProgrammingLimits {
            max_diagnostics: 0,
            ..Default::default()
        }),
        Err(Error::Limit {
            kind: "programming diagnostics",
            ..
        })
    ));
}
