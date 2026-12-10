use c4_project::{
    bundle::ProjectBundlePaths,
    native_xml::{NativeXmlLimits, import_native_c4p},
    native_xml_export::export_native_xml,
};
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};

fn archive(entries: &[(&str, &[u8])], method: zip::CompressionMethod) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer
            .start_file(
                *name,
                zip::write::SimpleFileOptions::default().compression_method(method),
            )
            .unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn original_accepted_c4p_wrapper_imports_and_keeps_both_hash_identities() {
    let archive = include_bytes!("../../../docs/evidence/project-format/native-synthetic.c4p");
    let xml = include_bytes!("../../../docs/evidence/project-format/native-siblings.xml");
    let temp = tempfile::tempdir().unwrap();
    let destination = temp.path().canonicalize().unwrap().join("imported");
    let receipt = import_native_c4p(archive, &destination, NativeXmlLimits::default()).unwrap();
    assert_eq!(
        receipt.archive_sha256,
        format!("{:x}", Sha256::digest(archive))
    );
    assert_eq!(
        receipt.project.source_sha256,
        format!("{:x}", Sha256::digest(xml))
    );
    assert_eq!(receipt.member, "project.xml");
    assert_eq!(receipt.project.summary.items, 8);
    let output = export_native_xml(
        &ProjectBundlePaths {
            project: receipt.project.paths.project,
            state: receipt.project.paths.state,
            system: receipt.project.paths.system,
        },
        NativeXmlLimits::default(),
    )
    .unwrap();
    assert_eq!(output.xml.as_bytes(), xml);
}

#[test]
fn unsafe_paths_resources_methods_and_invalid_xml_never_publish() {
    let xml = include_bytes!("../../../docs/evidence/project-format/native-empty.xml").as_slice();
    let mut cases = vec![
        archive(&[("../project.xml", xml)], zip::CompressionMethod::Deflated),
        archive(&[("/project.xml", xml)], zip::CompressionMethod::Deflated),
        archive(
            &[("nested/project.xml", xml)],
            zip::CompressionMethod::Deflated,
        ),
        archive(
            &[("project.xml", xml), ("driver.lua", b"unrepresented")],
            zip::CompressionMethod::Deflated,
        ),
        archive(&[("project.xml", xml)], zip::CompressionMethod::Stored),
        archive(
            &[("project.xml", b"\xff")],
            zip::CompressionMethod::Deflated,
        ),
        archive(
            &[(
                "project.xml",
                b"<currentstate><plugins>discarded?</plugins></currentstate>",
            )],
            zip::CompressionMethod::Deflated,
        ),
        vec![b'P', b'K'],
    ];
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_symlink(
            "project.xml",
            "elsewhere",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    cases.push(writer.finish().unwrap().into_inner());
    for bytes in cases {
        let temp = tempfile::tempdir().unwrap();
        let destination = temp.path().canonicalize().unwrap().join("rejected");
        assert!(import_native_c4p(&bytes, &destination, NativeXmlLimits::default()).is_err());
        assert!(!destination.exists());
    }
}

#[test]
fn compressed_and_expanded_size_limits_and_crc_are_checked_before_publication() {
    let original = include_bytes!("../../../docs/evidence/project-format/native-synthetic.c4p");
    let large = archive(
        &[("project.xml", &vec![b'A'; 100_000])],
        zip::CompressionMethod::Deflated,
    );
    assert!(large.len() < 1024);
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().canonicalize().unwrap();
    assert!(
        import_native_c4p(
            original,
            parent.join("compressed"),
            NativeXmlLimits {
                max_bytes: 32,
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(
        import_native_c4p(
            &large,
            parent.join("expanded"),
            NativeXmlLimits {
                max_bytes: 1024,
                ..Default::default()
            }
        )
        .is_err()
    );
    let mut corrupt = original.to_vec();
    let name = u16::from_le_bytes(corrupt[26..28].try_into().unwrap()) as usize;
    let extra = u16::from_le_bytes(corrupt[28..30].try_into().unwrap()) as usize;
    corrupt[30 + name + extra] ^= 0x40;
    assert!(
        import_native_c4p(&corrupt, parent.join("corrupt"), NativeXmlLimits::default()).is_err()
    );
    for name in ["compressed", "expanded", "corrupt"] {
        assert!(!parent.join(name).exists());
    }
}
