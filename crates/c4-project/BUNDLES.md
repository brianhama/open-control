# Offline project bundles

`c4-project::bundle` transfers the three controller databases as one checked
directory. It retains complete SQLite contents, including unfamiliar tables,
columns, triggers, indices, binary values, and schema/application version tags.
The bundle is an OpenControl format. Native DirectorState XML and Composer C4P files
still require separate format and lifecycle implementation.

Stop every database writer before export or restore. Three independent SQLite
backups do not provide one transaction across all three databases. The library
requires a process-state callback and checks it repeatedly. The CLI requires an
explicit offline assertion and passes that assertion through the caller hook.
It does not independently detect processes, differently named database writers,
or writers on another machine. Service orchestration must stop the writers and
keep them stopped for the entire transfer.

```sh
target/debug/director project export-bundle \
  /srv/opencontrol/project.db /srv/opencontrol/state.db /srv/opencontrol/system.db \
  /srv/opencontrol/backups/before-upgrade --offline-confirmed

target/debug/director project restore-bundle \
  /srv/opencontrol/backups/before-upgrade /srv/opencontrol/restored \
  --offline-confirmed
```

Both destinations must be new directories. Restore prepares a separate working
directory, which can be selected at the next controlled service start. It does
not replace an active project's files. Parent directories must already exist.
The CLI resolves existing source paths and the destination parent; the library
requires absolute paths without symbolic links or parent traversal.

The fixed files are `project.db`, `state.db`, `system.db`, and
`manifest.c4bundle`. The manifest records each standalone database's SHA-256,
byte count, user version, and application ID. It contains no project row values.
Hashes detect changed contents; the format does not authenticate who produced
the files. Restore rejects extra files (including WAL/journal sidecars), missing
files, symlinks, malformed manifests, digest/metadata mismatches, invalid SQLite
databases, and configured size-limit violations.

All copies and validation happen in private staging first. Publication reserves
a new destination, installs fixed files without replacement, and writes the
manifest last as the completion marker. Existing files and directories are
never merged or overwritten. A filesystem error during publication can leave
an incomplete destination; the returned error identifies that state. Keep the
destination parent free from concurrent external renames during publication.

The default limits are 1 GiB per database and 3 GiB combined. Database backup
uses SQLite's backup API and therefore includes committed WAL contents. The
output is logically consistent SQLite state; it does not promise the source's
exact disk layout, filesystem metadata, or uncommitted transactions.

Run the synthetic bundle tests with `cargo test -p c4-project --test bundle`.
