-- Native dman 3.3.3.660628-res empty-schema capture.
-- Provenance: docs/evidence/project-format/native-initialization.json.
CREATE TABLE agents (id INTEGER NOT NULL PRIMARY KEY UNIQUE, name TEXT NOT NULL UNIQUE, library TEXT);
CREATE TABLE system_properties (id INTEGER NOT NULL PRIMARY KEY UNIQUE, name TEXT NOT NULL UNIQUE, value TEXT);
CREATE INDEX system_properties_name_idx ON system_properties(name);
PRAGMA application_id=0;
PRAGMA user_version=0;
