from pathlib import Path
from collections import Counter
import json,sqlite3,hashlib
b=Path('F:/AI/Wenlan')
s=b/'studios'
db=sqlite3.connect((b/'studios-giga/memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True,timeout=15)
registered={Path(p):h for p,h in db.execute("select file_path,content_hash from source_sync_state where source_id='obsidian-studios'")}
indexed=Counter()
for p,n in db.execute("select source_id,count(*) from memories where source_id like 'obsidian-studios::%' group by source_id"):
 indexed[Path(p.split('::')[1])]+=n
expected=set(s.rglob('*.md'))
missing=expected-indexed.keys()
different=[p for p in expected if p in registered and hashlib.sha256(p.read_bytes()).hexdigest()!=registered[p]]
def groups(ps):return dict(Counter(p.parent.name for p in ps))
stats={'files':len(expected),'registered':len(registered),'indexed':groups(indexed),'missing':groups(missing),'hash_mismatch':len(different),'chunks':sum(indexed.values()),'embedded':db.execute("select count(*) from memories where embedding is not null").fetchone()[0]}
print(stats)
(b/'audit/coverage.json').write_text(json.dumps(dict(stats,missing_paths=sorted(map(str,missing)),different=list(map(str,different))),ensure_ascii=False,indent=2),'utf8')
