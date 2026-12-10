-- Native dman 3.3.3.660628-res empty-schema capture.
-- Provenance: docs/evidence/project-format/native-initialization.json.
CREATE TABLE bindings (id INTEGER NOT NULL PRIMARY KEY UNIQUE, item_id INTEGER NOT NULL, binding_id INTEGER NOT NULL, FOREIGN KEY(item_id) REFERENCES items(id));
CREATE TABLE bound_consumers (id INTEGER NOT NULL PRIMARY KEY UNIQUE, item_id INTEGER NOT NULL, binding_id INTEGER NOT NULL, name TEXT NOT NULL, bound_classes TEXT NOT NULL, parent_id INTEGER NOT NULL, FOREIGN KEY(parent_id) REFERENCES bindings(id), FOREIGN KEY(item_id) REFERENCES items(id));
CREATE TABLE code_items (id INTEGER NOT NULL PRIMARY KEY UNIQUE, code_item_id INTEGER NOT NULL, event_id INTEGER NOT NULL, parent_id INTEGER NOT NULL, position INTEGER NOT NULL, item_id INTEGER NOT NULL, type INTEGER NOT NULL, display TEXT, cmdcond TEXT, creator INTEGER, creator_state TEXT, enabled INTEGER DEFAULT 1, expr_rank INTEGER DEFAULT 0, FOREIGN KEY(event_id) REFERENCES events(id) ON DELETE CASCADE);
CREATE TABLE events (id INTEGER NOT NULL PRIMARY KEY UNIQUE, item_id INTEGER NOT NULL, event_id INTEGER NOT NULL, UNIQUE(item_id, event_id), FOREIGN KEY(item_id) REFERENCES items(id) ON DELETE CASCADE);
CREATE TABLE item_properties(id INTEGER NOT NULL PRIMARY KEY UNIQUE, item_id INTEGER NOT NULL, name TEXT NOT NULL, value TEXT, FOREIGN KEY(item_id) REFERENCES items(id));
CREATE TABLE items (id INTEGER NOT NULL PRIMARY KEY UNIQUE, parent_id INTEGER NOT NULL, name TEXT NOT NULL, type INTEGER NOT NULL, position INTEGER NOT NULL, driver_file TEXT, enabled INTEGER DEFAULT 1, created_datetime TEXT, modified_datetime TEXT );
CREATE TABLE network_bindings (id INTEGER NOT NULL PRIMARY KEY UNIQUE, item_id INTEGER NOT NULL, binding_id INTEGER NOT NULL, address_type INTEGER NOT NULL, ssdp_type TEXT NOT NULL, uuid TEXT, address TEXT, UNIQUE(item_id, binding_id), FOREIGN KEY(item_id) REFERENCES items(id));
CREATE TABLE project_settings (id INTEGER NOT NULL PRIMARY KEY UNIQUE, name TEXT NOT NULL UNIQUE, value TEXT);
CREATE TABLE variables (id INTEGER NOT NULL PRIMARY KEY UNIQUE, item_id INTEGER NOT NULL, variable_id INTEGER NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL, type INTEGER NOT NULL, readonly INTEGER NOT NULL, hidden INTEGER NOT NULL, description TEXT, UNIQUE(item_id, variable_id, name), FOREIGN KEY(item_id) REFERENCES items(id));
CREATE INDEX bindings_binding_id_idx ON bindings(binding_id);
CREATE INDEX bindings_item_id_idx ON bindings(item_id);
CREATE INDEX bound_consumers_item_id_idx ON bound_consumers(item_id);
CREATE INDEX bound_consumers_parent_id_idx ON bound_consumers(parent_id);
CREATE INDEX code_items_event_id_idx ON code_items(event_id);
CREATE INDEX code_items_item_id_idx ON code_items(item_id);
CREATE INDEX events_item_id_idx ON events(item_id);
CREATE INDEX item_properties_item_id_idx ON item_properties(item_id);
CREATE INDEX network_bindings_item_id_idx ON network_bindings(item_id);
CREATE INDEX project_settings_name_idx ON project_settings(name);
CREATE INDEX variables_item_id_idx ON variables(item_id);
CREATE TRIGGER TriggerAfterUpdateUpdateModifiedDateTime  AFTER UPDATE  ON items FOR EACH ROW  BEGIN  UPDATE items SET modified_datetime =  strftime('%Y-%m-%dT%H:%M:%SZ', 'now')  WHERE id = old.id;  END;
PRAGMA application_id=0;
PRAGMA user_version=4;
