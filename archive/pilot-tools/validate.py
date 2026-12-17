from pathlib import Path
import sqlite3, numpy as np
b=Path('F:/AI/Wenlan')
def open_db(f):
 return sqlite3.connect(f.as_uri()+'?mode=ro',uri=True,timeout=5)
src=sqlite3.connect((b/'snapshot/origin_memory.db').as_uri()+'?immutable=1',uri=True)
ids=[x[0] for x in src.execute('select id from memories where embedding is null order by id limit 4096')]
original=src.execute('select id,embedding from memories where embedding is not null order by id limit 64').fetchall()
def get(c,key):
 return c.execute('select embedding from memories where id=?',(key,)).fetchone()[0]
ref=None
for root in sorted(b.glob('test-*-*-*')):
 if not (root/'server.log').exists():continue
 c=open_db(root/'memorydb/origin_memory.db')
 assert all(get(c,k)==v for k,v in original)
 v=[get(c,k) for k in ids]
 if not all(v):continue
 mat=np.stack([np.frombuffer(y,dtype='<f4') for y in v])
 assert mat.shape==(4096,768) and np.isfinite(mat).all()
 mat/=np.linalg.norm(mat,axis=1,keepdims=True)
 if ref is None:ref=mat
 print(root.name,'min cosine',np.min((mat*ref).sum(axis=1)),flush=True)
