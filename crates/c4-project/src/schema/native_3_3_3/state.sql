-- Native dman 3.3.3.660628-res empty-schema capture.
-- Provenance: docs/evidence/project-format/native-initialization.json.
CREATE TABLE item_state (id INTEGER NOT NULL PRIMARY KEY UNIQUE, item_id INTEGER NOT NULL, name TEXT NOT NULL, value TEXT, UNIQUE(item_id, name));
CREATE TABLE plugin_state (id INTEGER NOT NULL PRIMARY KEY UNIQUE, plugin_name TEXT NOT NULL, name TEXT NOT NULL, value TEXT, UNIQUE(plugin_name, name));
CREATE INDEX item_state_item_id_idx ON item_state(item_id);
CREATE INDEX item_state_name_idx ON item_state(name);
CREATE INDEX plugin_state_plugin_name_idx ON plugin_state(plugin_name);
PRAGMA application_id=0;
PRAGMA user_version=0;
