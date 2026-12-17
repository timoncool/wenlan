from issue_vectors import enc
from expand_local import *
import numpy as np
test=b.parent/'audit/studio-test'
queries=j.loads((test/'queries.json').read_bytes())
qs=[x['query'] for x in queries]
cache=test/'query-embeddings.npy'
if not cache.exists():np.save(cache,enc(['Instruct: Given a query, retrieve relevant passages\nQuery: '+q for q in qs]))
q=np.load(cache)
c=sqlite3.connect((b.parent/'studios-context/memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
rows=c.execute('select m.source_id,m.content,t.description,t.vector,m.chunk_index from studio_context t join memories m on m.rowid=t.rowid').fetchall()
scores=q@np.frombuffer(b''.join(x[3] for x in rows),np.float32).reshape(-1,1024).T
gold=j.loads((test/'gold.json').read_bytes())
def ev(scores):
 n=[];src=[]
 for g,ss in zip(gold,scores):
  refs=[r['file'] for r in g['refs']]
  rank=np.argsort(-ss)[:30]
  def pos(check):return next((i+1 for i,k in enumerate(rank) if check(rows[k])),99)
  a=pos(lambda row:any(f in row[0] for f in refs));src.append(a)
  r=pos(lambda row:any(f in row[0] for f in refs) and g['anchor'].lower() in row[1].lower());n.append(r)
  print(g['id'],a,r,rows[rank[0]][2].split('\n')[0][-49:])
 print('all',[(k,sum(a<=k for a in src),sum(a<=k for a in n)) for k in [1,5,10,20]])
ev(scores)
