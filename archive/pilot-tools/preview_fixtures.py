"""Build local test input from the actual memory chunks. Never modifies Wenlan."""
from pathlib import Path
import json,sqlite3,sys
db=sqlite3.connect('file:F:/AI/Wenlan/studios-giga/memorydb/origin_memory.db?mode=ro',uri=True)
db.execute('begin')
preview=json.loads(Path(sys.argv[1]).read_bytes())
pages=preview if isinstance(preview,list) else preview['pages']
with Path(sys.argv[2]).open('x',encoding='utf8') as out:
    for p in pages:
        chunks=[]
        for source in p['source_memory_ids']:
            rows=db.execute("""select chunk_index,content from memories where source='memory' and source_id=?
                 and pending_revision=0 and held_reason is null order by chunk_index""",(source,)).fetchall()
            if not rows or [r[0] for r in rows]!=list(range(len(rows))):
                raise ValueError(source)
            chunks.append([r[1] for r in rows])
        print(json.dumps(dict(title=p['title'],content=p['content'],chunks=chunks),ensure_ascii=False),file=out)
print(len(pages),'pages')
