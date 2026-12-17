from pathlib import Path as P
import sqlite3,numpy as np,json,sys,statistics,re
base=P('F:/AI/Wenlan/bench-v3')
def data(p):
 c=sqlite3.connect((p/'memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
 rows=c.execute("select source_id,chunk_index,content,embedding from memories order by source_id,chunk_index").fetchall()
 c.close()
 return [r[:3] for r in rows],np.stack([np.frombuffer(r[3],dtype='<f4') for r in rows])
ref,m=data(base/'base4')
def vecnorm(a):return np.linalg.norm(a,axis=1)
def perf(p):
 ids,x=data(p)
 assert ids==ref and x.shape==m.shape and np.isfinite(x).all()
 scores=(x*m).sum(axis=1)/(vecnorm(m)*vecnorm(x))
 logs=(p/'server.log').read_text('utf8',errors='replace')
 d={}
 for k in ['read_us','inference_us','commit_us']:
  v=[int(i) for i in re.findall(k+'=(\\d+)',logs)]
  if v:d[k]=round(sum(v)/1e6,4)
 return dict(rows=len(x),min_cos=float(scores.min()),p01_cos=float(np.quantile(scores,.01)),mean_cos=float(scores.mean()),**d)
r={}
for f in P('kb-audit-1216').glob('ab*.log'):
 for l in f.read_text('utf8',errors='replace').splitlines():
  if ' 272 0 3550 3550 ' in l:
   s=l.split()
   r[s[0]]=dict(stored=float(s[5]),elapsed=float(s[6]),**perf(base/s[0]))
   print(s[0],s[6],r[s[0]]['commit_us'],round(r[s[0]]['min_cos'],6))
P('kb-audit-1216/benchmarks.json').write_text(json.dumps(r,indent=2))
