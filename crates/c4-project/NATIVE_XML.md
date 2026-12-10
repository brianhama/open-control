# Native database initialization and currentstate XML

The initializer and bounded XML transfer APIs support database initialization
and project transfer. They operate on
explicit files and new private directories. Importing XML never loads drivers,
executes programming or contacts devices.

## Initialize an empty profile

`initialize::create_native_profile(NEW_ABSOLUTE_DIRECTORY)` creates `project.db`,
`state.db` and `system.db` using the bundled table/index/trigger SQL.
Project user_version is 4; state/system versions and all application IDs are 0.
Every table is empty. The initializer does not invent a root item, variable
agent, current-item counter, system property or agent library list.

All three databases are built and checked in staging. The destination must not
exist, including as an empty directory or symbolic link. It must have an
existing absolute parent with no parent traversal or symlink components. The
new directory is mode 0700 and its files are mode 0600. A metadata completion
marker is published last. A publication error can leave an incomplete directory
and returns a receipt; there is no claim of one atomic multi-file transaction
or power-loss durability. Keep the destination parent quiescent.

This profile does not resolve the native item/variable allocator in every
bootstrap context. Existing working-store allocation rules remain separate.
A zero-row schema does not specify the first AddVariable allocation.

## Import the XML projection

`native_xml::import_native_xml(XML, NEW_ABSOLUTE_DIRECTORY, NativeXmlLimits)`
validates the complete input and populates privately staged native-profile
databases before reserving the final destination. The supported projection is:

- Root `currentstate` with sections `properties`, `systemitems`, `bindings`,
  `networkbindings`, `event_mgr`, `variables` and an empty `plugins` section.
- A project hierarchy using item types 1–4, 6 and 7; names, C4I
  references, enabled flags, creation times and scalar driver item properties.
- project item-data settings and their native defaults, including
  Boolean conversion and the `din_rail_c4_panel` → `din_rail_panel` mapping.
- Default item state and named scalar state values; escaped text stays text.
- Binding definitions with single bound-class text, network binding
  fields, variable attributes/value text and events with no code bodies.

Import always materializes item 100001, named `Fake Variable Agent`,
type 9, even when its own empty XML export is imported. It also persists the
`iditemcurrent` value as `current_item_id`. These are import effects; native
schema initialization alone has zero rows. Sibling import positions are 1, 3,
5, …. Creation time
for the implicit variable agent is generated from the current UTC clock.

The parser rejects unknown sections/attributes, multiple top-level items,
unsupported item types, namespaces, DTDs, ambiguous identities, invalid owners,
code bodies, plugin payloads, binary state, nonempty project-info fragments,
nested scalar item data and multiple bound-class elements. These are explicit
supported-subset policies, not claims about permissive native parser errors.
Unsupported input fails without publishing a destination; nothing is silently
discarded. SQLite failures in staged population likewise leave no final output.

The `imported.c4state` marker records profile, source hash and item count, without
private values. It replaces the initializer's empty-state marker. Fixed-name
database files and the import marker are linked without replacement, with the
marker last. Partial publication remains possible on an I/O failure; an
incomplete directory must not be selected as live state. The API never replaces
existing controller files and does not implement in-place/coerced import.

## Export the supported projection

`native_xml_export::export_native_xml(PATHS, NativeXmlLimits)` reads explicit
project/state/system databases and returns an XML string and a receipt. It
preserves the supported XML format, including
root version metadata, element order, scalar escaping, enabled flags, binding
shape and variable attribute order. It does not emit the SOAP-only `geo` object
in native file item data.

The exporter fails on nonempty unsupported programming/plugin/system data,
unknown data that would be omitted, invalid XML property element names and
other unrepresented structures. This API is separate from the
lossless three-database [bundle format](BUNDLES.md).

Keep all source writers stopped during export. Separate read-only snapshots
are not an online transaction across three independent databases. XML output
can contain private state and property values; the CLI uses an explicit new
private output file and prints only metadata to stdout.

## Finite C4P wrapper

`native_xml::import_native_c4p(BYTES, NEW_DIRECTORY, NativeXmlLimits)` accepts the
archive envelope consisting of one unencrypted deflated
regular file named exactly `project.xml`. It reads that member in memory and
passes it to the same strict XML importer. It never extracts archive paths.
Directories, links, traversal, extra resources, other compression methods and
encrypted entries fail. Both compressed input and decoded XML have the
configured `max_bytes` bound; the ZIP member's length and CRC must validate.

The receipt has a separate `archive_sha256`, archive length, member name and
nested `project` receipt. `project.source_sha256` continues to identify the
decoded XML projection.

## Limits and scope

Default input/output is bounded to 16 MiB, with at most 500,000 XML nodes,
64 levels and 100,000 items including the reserved variable agent. Limit
configuration is itself bounded. Parsing has no external entity expansion.

This is not complete native DirectorState/C4P compatibility. C4P archives with
driver/package resources, programming tree serialization, agents,
binary/encrypted state, arbitrary versions, old-schema migrations, full error
behavior and exact native persistence timing remain required work. A library
schema initializer does not establish Director startup or client/device readiness.

## CLI and verification

The Director project commands use an explicit offline assertion, matching the
existing bundle workflow:

```sh
director project initialize-native /private/tmp/new-profile --offline-confirmed
director project import-native-xml synthetic.xml /private/tmp/new-import --offline-confirmed
director project import-native-c4p synthetic.c4p /private/tmp/new-archive-import --offline-confirmed
director project export-native-xml /private/tmp/new-import/project.db \
  /private/tmp/new-import/state.db /private/tmp/new-import/system.db \
  new-state.xml --offline-confirmed
cargo test -p c4-project --locked --test initialize --test native_xml --test native_xml_export --test native_c4p
```
