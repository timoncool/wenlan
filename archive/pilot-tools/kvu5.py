import time,sqlite3,json,requests,numpy as np,subprocess,os,sys,re,statistics,random
from pathlib import Path as P
b=P('F:/AI/Wenlan');root=b/'models/compare';log=b/'logs'
db=sqlite3.connect((b/'snapshot/origin_memory.db').as_uri()+'?immutable=1',uri=True)
spec=__import__('pathlib').Path('local-spec.txt').read_text('utf8')
spec=[l.split('|') for l in spec.splitlines()]
def corpus():
 docs={}
 def put(k,s):
  if k in docs:return
  s=re.sub(r'\s+',' ',s).strip()
  docs[k]=s
 for word,*_ in spec:
  rows=db.execute("select m.id,m.content from memories_fts f join memories m on m.rowid=f.rowid where memories_fts match ? and length(m.content) between 110 and 650 order by f.rank limit 120",('"'+word+'"',)).fetchall()
  for lang in [0,1]:
   count=0
   for k,s in rows:
    if int(len(re.findall('[а-яА-Я]',s))>25)!=lang or word.lower() not in s.lower() or k in docs:continue
    put(k,s);count+=1
    if count>=5:break
  if not any(word.lower() in v.lower() for v in docs.values()):
   k,s=db.execute("select m.id,m.content from memories_fts f join memories m on m.rowid=f.rowid where memories_fts match ? limit 1",('"'+word+'"',)).fetchone()
   idx=s.lower().find(word.lower());put(k,s[max(idx-200,0):idx+340])
 for k,s in db.execute('select id,content from memories where length(content) between 160 and 600 order by id limit 1024'):
  if len(docs)>=512:break
  put(k,s)
 return list(docs.values())
docs=corpus()
questions=[x[l] for l in [1,2,0] for x in spec]
def norm(m):
 a=np.asarray(m,dtype='f');assert np.isfinite(a).all() and np.linalg.norm(a,axis=1).min()>0
 return a/np.linalg.norm(a,axis=1,keepdims=True)
def score(d,q):
 sim=norm(q)@norm(d).T
 out={}
 for l,lang in enumerate(['ru','en','exact','ru-en','en-ru']):
  ranks=[]
  for j,(term,*_) in enumerate(spec):
   row=sim[j+len(spec)*(l if l<3 else l-3)]
   order=[i for i in np.argsort(-row) if l<3 or (len(re.findall('[а-яА-Я]',docs[i]))>25)==(l==4)]
   ranks.extend([next((k+1 for k,i in enumerate(order) if term.lower() in docs[i].lower()),None)])
  rr=[r for r in ranks if r]
  out[lang]=[sum(r<=5 for r in rr),len(rr),round(float(np.mean([1/r for r in rr])),3)]
 return out
def run(name,encode,gpu):
 query='Instruct: Given a query, retrieve relevant passages\nQuery: '
 if name in ('harrier','qwen'):query='Instruct: Given a web search query, retrieve relevant passages that answer the query\nQuery: '
 if name=='jina':query='Query: '
 qs=[query+s for s in questions]
 ds=[('Document: ' if name=='jina' else '')+t for t in docs]
 encode(qs[:1]);lat=[]
 for q in qs[:6]:
  t=time.perf_counter();encode([q]);lat.append(1000*(time.perf_counter()-t))
 print(name,gpu,'latency',round(statistics.median(lat),2),flush=True)
 if not gpu:return
 rate={}
 for n in [4,8,16,32]:
  t=time.perf_counter()
  for i in range(0,96,n):encode(ds[i:i+n])
  rate[n]=round(96/(time.perf_counter()-t),1)
 print(name,rate,flush=True)
 def batched(items):
  n=max(rate,key=rate.get)
  return np.vstack([encode(items[i:i+n]) for i in range(0,len(items),n)])
 t=time.perf_counter();d=batched(ds);r=round(len(ds)/(time.perf_counter()-t),2)
 q=batched(qs)
 print(name,'final',r,d.shape,score(d,q),flush=True)
 np.savez(b/'audit'/(name+'.npz'),d=d,q=q)
def gg(name,gpu):
 f=next(p for p in root.rglob('*.gguf') if {'jina':'v5-small','harrier':'harrier','qwen':'qwen3','giga':'giga-embeddings-480'}[name] in p.name.lower())
 folder='llama.cpp-win-x86_64-'+('nvidia-cuda13-' if gpu else '')+'avx2-2.86.0'
 exe=P.home()/'.lmstudio/extensions/backends'/folder/'llama-server.exe'
 base='http://127.0.0.1:18546'
 with (log/(name+str(gpu)+'.log')).open('wb') as out:
  p=subprocess.Popen([str(exe),'-m',str(f),'--host','127.0.0.1','--port','18546','--embedding','--no-webui','-kvu','-cb','--pooling','mean' if name=='giga' else 'last','-ngl','99' if gpu else '0','-fa','on' if gpu else 'off','-c','32768','-b','8192','-ub','8192','-np',('32' if gpu else '1'),'-t','8','--no-warmup'],stdout=out,stderr=out,creationflags=subprocess.CREATE_NO_WINDOW)
  sess=requests.Session();sess.trust_env=False
  try:
   for _ in range(300):
    if p.poll()!=None:raise RuntimeError(str(f)+' exit '+str(p.returncode))
    try:
     if sess.get(base+'/health',timeout=1).ok:break
    except requests.RequestException:pass
    time.sleep(.1)
   def enc(x):
    r=sess.post(base+'/v1/embeddings',json={'input':x,'encoding_format':'float'},timeout=90)
    if not r.ok:raise ValueError(r.status_code,r.text[:140])
    vals=r.json()['data'];assert len(vals)==len(x)
    return np.asarray([row['embedding'] for row in sorted(vals,key=lambda row:row['index'])])
   run(name,enc,gpu)
  finally:
   if p.poll()==None:p.terminate();p.wait(timeout=10)
if __name__=='__main__':
 for name in sys.argv[1:]:
  for gpu in [True]:
   try:gg(name,gpu)
   except Exception as e:print(name,repr(e),flush=True)
