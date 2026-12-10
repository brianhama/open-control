# c4-protobuf

Typed Rust protobuf bindings generated from five interface descriptors. The crate
contains **115 message types and 7 enums**, including 113 system
event payload types. These types implement wire encoding and decoding; they do
not implement event dispatch, notifications, authentication or device behavior.

Generated source is checked in; normal builds do not execute protoc or the
maintenance generator.

`director schemas` reads the checked-in descriptor set and generation metadata.
Its JSON inventory includes message fields, nested declarations, enum values and
aliases. `cargo test -p c4-protobuf --test manifest --offline` verifies this inventory.

```rust
use c4_protobuf::{Message, pb::OnVariableChangedDataPBuf};

let payload = [0x08, 0x26, 0x10, 0x2a];
let event = OnVariableChangedDataPBuf::decode(&payload[..])?;
assert_eq!(event.id_device, 42);
# Ok::<(), prost::DecodeError>(())
```

## Regeneration

The checked-in output uses prost-build/prost/prost-types **0.14.6** and protoc
**29.3**. The generator's independent `Cargo.lock` pins its transitive build
dependencies. Use the same protoc release for reproducible descriptor bytes.

From the repository root:

```sh
python3 crates/c4-protobuf/generate.py
python3 crates/c4-protobuf/generate.py --check --offline
cargo test -p c4-protobuf --offline
```

`--check` generates into a temporary directory and compares all three outputs
without modifying the checked-in files. `--offline` requires an existing Cargo
cache. The generator is an independent maintenance package under `generator/`;
the main workspace does not need its build dependencies.

Conformance tests check message field names, numbers, labels and types, and
enum names and values against schema descriptors. They also check wire bytes
for variable-change and device-online events, nested Duration, and message/response
wrappers. These checks cover serialization, not runtime event behavior.

## Aliases and unknown data

The source schema declares `VT_NUMBER = VT_INT = 2`. Rust enums cannot have two
variants with the same numeric discriminant, so prost emits `VtNumber`. This
crate explicitly preserves the schema alias as
`VariableTypePEnum::VT_INT` and includes it in
`VariableTypePEnum::from_original_name("VT_INT")`. The raw descriptors retain
both schema names. Generated `from_str_name` is unchanged and follows prost's
canonical naming behavior.

Protobuf enum fields are stored as `i32`; unrecognized enum numbers remain
available in those fields. Use `Enum::try_from(raw)` when an unknown value must
remain distinguishable from the default. Generated convenience getters may
return a default for unrecognized numeric values.

Prost drops unknown **fields** when decoding and re-encoding generated structs.
For variable-change events, use `events::VariableChangeEvent`: its `message`
contains the generated `OnVariableChangedDataPBuf`, while `unknown_fields`
retains supported wire values across edits. `decode(bytes, max_bytes)` and
`encode(max_bytes)` enforce byte limits; serialization writes declared fields
before stored unknowns. Known tags
with a different wire shape are retained as unknown. Known string fields must
be UTF-8; unknown byte fields may contain arbitrary bytes.

The adapter normalizes varint spellings and does not support unknown groups.
It preserves field values rather than promising byte-identical forwarding.
Other generated event types still require retaining original payload bytes
when forwarding newer firmware data. The `c4-protocol` wrapper codecs separately
preserve unknown fields for the wrappers they implement. Retention for every
typed event remains a compatibility requirement; no NetworkHealth schema was
invented from the bounded serializer sample.
