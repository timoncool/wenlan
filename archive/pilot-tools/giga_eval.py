from pathlib import Path as P
import sys,os,time,subprocess,requests,numpy as np,json
b=P('F:/AI/Wenlan');log=b/'logs';root=b/'models/compare/giga-test';outdir=b/'audit/giga-eval'
sys.path.insert(0,str(outdir/'lib'))
import duckdb
def run(name,encode,gpu):
 for ds in ('NanoSciFact','RuBQRetrieval'):
  def load(k):return duckdb.read_parquet(str(outdir/(ds+'-'+k+'.parquet'))).fetchall()
  docs=load('corpus');qs=load('queries');rel={}
  for i,j,*s in load('qrels'):
   if not s or s[0]>0:rel.setdefault(i,set()).add(j)
  def matrix(items):
   order=sorted(range(len(items)),key=lambda i:len(items[i]))
   a=np.empty((len(items),1024),np.float32)
   def batch(ids):
    try:a[ids]=encode([items[i] for i in ids])
    except ValueError:
     if len(ids)<2:raise
     batch(ids[:len(ids)//2]);batch(ids[len(ids)//2:])
   for k in range(0,len(order),32):
    batch(order[k:k+32])
    if k%8192==0:print(name,ds,k,len(order),flush=True)
   assert np.isfinite(a).all() and np.linalg.norm(a,axis=1).min()>0
   return a/np.linalg.norm(a,axis=1,keepdims=True)
  q=matrix(['Instruct: Given a query, retrieve relevant passages\nQuery: '+t for i,t in qs])
  start=time.perf_counter();d=matrix([((title[0] or '')+' '+t).strip() if title else t for i,t,*title in docs])
  rate=len(docs)/(time.perf_counter()-start);res={}
  for k in range(0,len(q),64):
   for (i,_),row in zip(qs[k:k+64],q[k:k+64]@d.T):
    ids=np.argpartition(-row,10)[:10];ids=ids[np.argsort(-row[ids])]
    hits=np.array([docs[j][0] in rel[i] for j in ids]);disc=1/np.log2(np.arange(2,12))
    res[i]=[int(hits[:5].any()),float(hits@disc/disc[:len(rel[i])].sum())]
  print('RESULT',name,ds,len(res),np.mean(list(res.values()),axis=0),rate,flush=True)
  (outdir/(name+'-'+ds+'.json')).write_text(json.dumps(res))
s=P('kb-audit-1216/kvu5.py').read_text('utf8')
exec(s[s.index('def gg('):s.index('if __name__')].replace(' f=next(p for p in root.rglob',' f=weight #').replace("name=='giga'","True"))
for variant in sys.argv[1:]:
 weight=next(root.glob('*-'+variant+'.gguf'))
 gg(variant,True)
