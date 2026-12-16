import sqlite3,os,json,time,statistics,sys
from pathlib import Path
import numpy as np
dim=int(os.getenv('WENLAN_DIM','768'))
base=Path(__file__).resolve().parents[1]
c=sqlite3.connect(':memory:',isolation_level=None)
c.enable_load_extension(True)
c.load_extension(str(Path(sys.argv[1]).resolve()))
c.enable_load_extension(False)
c.execute('CREATE TABLE memories(embedding BLOB)')
c.executescript((base/'crates/wenlan-core/src/flat.sql').read_text())
r=np.random.default_rng(123)
def rand(n):
 a=r.standard_normal((n,dim),dtype='f')
 return a/np.linalg.norm(a,axis=1,keepdims=True)
def query(q,k):
 return json.loads(c.execute('SELECT wenlan_knn(?,?)',(q.tobytes(),k)).fetchone()[0])
def fill(n):
 a=rand(n)
 c.execute('begin')
 c.executemany('insert into memories values (?)',((x.tobytes(),) for x in a))
 c.execute('commit')
 return a
assert query(rand(1),10)==[]
a=fill(4127)
for k in (1,5,10,128,257):
 q=rand(1)[0];out=query(q,k)
 assert np.array_equal(np.argsort(-(a@q))[:k]+1,out),k
q=a[0]
c.execute('begin');c.execute('delete from memories where rowid=1')
assert query(q,1)!=[1]
c.execute('rollback')
assert query(q,1)==[1]
c.execute('delete from memories where rowid=1')
c.execute('update memories set embedding=? where rowid=7',(q.tobytes(),))
assert query(q,1)==[7]
c.execute('update memories set embedding=NULL where rowid=7')
assert query(q,1)!=[7]
print('passed: search, rollback, delete, update, null; tiled',os.getenv('WENLAN_TILED'),flush=True)
if 'large' in sys.argv:
 c.execute('delete from memories')
 a=fill(605010)
 q=rand(1)[0];ref=np.argsort(-(a@q))[:10]+1
 t=time.perf_counter();out=query(q,10);print('cold',time.perf_counter()-t,out,ref,flush=True)
 assert np.array_equal(ref,out)
 for k in (10,50):
  times=[]
  for q in rand(100):
   t=time.perf_counter();query(q,k);times.append((time.perf_counter()-t)*1000)
  print('k',k,'p50/p95 ms',np.percentile(times,[50,95]),flush=True)
