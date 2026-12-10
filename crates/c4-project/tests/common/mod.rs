use rusqlite::Connection;
use std::path::Path;

pub fn fixture(path: &Path) {
    Connection::open(path).unwrap().execute_batch("PRAGMA user_version=4;
    CREATE TABLE items(id INTEGER PRIMARY KEY,parent_id INTEGER,name TEXT,type INTEGER,position INTEGER,driver_file TEXT,enabled INTEGER,created_datetime TEXT,modified_datetime TEXT);
    CREATE TABLE bindings(id INTEGER PRIMARY KEY,item_id INTEGER NOT NULL REFERENCES items(id),binding_id INTEGER NOT NULL);
    CREATE TABLE bound_consumers(id INTEGER PRIMARY KEY,item_id INTEGER,binding_id INTEGER,name TEXT,bound_classes TEXT,parent_id INTEGER REFERENCES bindings(id));
    CREATE TABLE events(id INTEGER PRIMARY KEY,item_id INTEGER,event_id INTEGER);
    CREATE TABLE code_items(id INTEGER,code_item_id INTEGER,event_id INTEGER,parent_id INTEGER,position INTEGER,item_id INTEGER,type INTEGER,display TEXT,cmdcond TEXT,creator INTEGER,creator_state TEXT,enabled INTEGER,expr_rank INTEGER);
    CREATE TABLE item_properties(id INTEGER,item_id INTEGER,name TEXT,value TEXT);
    CREATE TABLE network_bindings(id INTEGER,item_id INTEGER,binding_id INTEGER,address_type INTEGER,ssdp_type TEXT,uuid TEXT,address TEXT);
    CREATE TABLE project_settings(id INTEGER,name TEXT,value TEXT);
    CREATE TABLE variables(id INTEGER PRIMARY KEY,item_id INTEGER NOT NULL REFERENCES items(id),variable_id INTEGER NOT NULL,name TEXT NOT NULL,value TEXT NOT NULL,type INTEGER NOT NULL,readonly INTEGER NOT NULL,hidden INTEGER NOT NULL,description TEXT,future BLOB DEFAULT X'00FF',UNIQUE(item_id,variable_id,name));
    CREATE TABLE future_state(value BLOB);
    INSERT INTO future_state VALUES(X'ABCDEF');
    CREATE TABLE audit(value TEXT);
    CREATE TRIGGER future_audit AFTER UPDATE ON variables BEGIN INSERT INTO audit VALUES(new.value); END;
    INSERT INTO items VALUES(100001,0,'Synthetic',9,0,'',1,NULL,NULL);
    INSERT INTO variables(id,item_id,variable_id,name,value,type,readonly,hidden,description) VALUES(1,100001,1,'Synthetic','before',1,0,0,NULL);").unwrap();
}
