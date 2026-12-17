from verify_v3 import *
d=b/'bench-v3'
src=sqlite3.connect((d/'base4/memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
path=d/'seed-null.db'
assert not path.exists()
dest=sqlite3.connect(path);src.backup(dest);src.close()
with dest:
 dest.execute('UPDATE memories SET embedding=NULL')
print(dest.execute('select count(*),count(embedding) from memories').fetchone())
dest.close()
