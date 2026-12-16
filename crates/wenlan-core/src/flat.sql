-- Opt-in on a separate root. Keep embeddings and FTS; only the derived graph is removed.
BEGIN IMMEDIATE;
CREATE TABLE IF NOT EXISTS wenlan_flat_log(seq INTEGER PRIMARY KEY AUTOINCREMENT, rid INTEGER NOT NULL);
CREATE TRIGGER IF NOT EXISTS wenlan_flat_ins AFTER INSERT ON memories WHEN NEW.embedding IS NOT NULL
BEGIN INSERT INTO wenlan_flat_log(rid) VALUES (NEW.rowid); END;
CREATE TRIGGER IF NOT EXISTS wenlan_flat_upd AFTER UPDATE OF embedding ON memories
BEGIN INSERT INTO wenlan_flat_log(rid) VALUES (NEW.rowid); END;
CREATE TRIGGER IF NOT EXISTS wenlan_flat_del AFTER DELETE ON memories WHEN OLD.embedding IS NOT NULL
BEGIN INSERT INTO wenlan_flat_log(rid) VALUES (OLD.rowid); END;
DROP INDEX IF EXISTS memories_vec_idx;
COMMIT;
