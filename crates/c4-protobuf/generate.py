#!/usr/bin/env python3
"""Regenerate or verify checked-in protobuf bindings."""

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="compare temporary generation to checked-in files")
    parser.add_argument("--offline", action="store_true", help="require cached Cargo dependencies")
    args = parser.parse_args()
    crate = Path(__file__).resolve().parent
    root = crate.parent.parent
    evidence = root / "docs/evidence/protobuf"
    original = json.loads((evidence / "manifest.json").read_text())
    names = [
        "C4DirectorTypesPBuf.proto", "C4MessagePBuf.proto", "C4TypesPBuf.proto",
        "DirectorEventPEnum.proto", "SystemEventDataPBuf.proto",
    ]
    destination = crate / "src/generated"
    command = ["cargo", "run", "--locked", "--manifest-path", str(crate / "generator/Cargo.toml")]
    if args.offline:
        command.append("--offline")
    with tempfile.TemporaryDirectory(prefix="c4-protobuf-") as temporary:
        generated = Path(temporary)
        subprocess.run(command + ["--", str(generated)], check=True, cwd=root)
        source = (generated / "c4.pb.rs").read_text()
        messages = sum(line.startswith("pub struct ") for line in source.splitlines())
        enums = sum(line.startswith("pub enum ") for line in source.splitlines())
        if (messages, enums) != (115, 7):
            raise SystemExit(f"unexpected generated coverage: {messages} messages, {enums} enums")
        metadata = {
            "source_library_sha256": original["source_sha256"],
            "schema_files_sha256": {name: sha256(evidence / name) for name in names},
            "prost_build_version": "0.14.6",
            "protoc_version": subprocess.check_output(["protoc", "--version"], text=True).strip(),
            "recovered_message_count": messages,
            "recovered_enum_count": enums,
            "generated_sha256": {name: sha256(generated / name) for name in ["c4.pb.rs", "descriptor_set.bin"]},
            "runtime_observed": False,
        }
        (generated / "provenance.json").write_text(json.dumps(metadata, indent=2) + "\n")
        for name in ["c4.pb.rs", "descriptor_set.bin", "provenance.json"]:
            if args.check:
                if not (destination / name).is_file() or (destination / name).read_bytes() != (generated / name).read_bytes():
                    raise SystemExit(f"generated file differs: {destination / name}")
            else:
                destination.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(generated / name, destination / name)
    print(f"{'Verified' if args.check else 'Generated'} {messages} messages and {enums} enums.")


if __name__ == "__main__":
    main()
