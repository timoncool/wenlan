from verify_v3 import *
import concurrent.futures as cf,requests,orjson,statistics,random
c=sqlite3.connect((b/'bench-v3/seed-null.db').as_uri()+'?mode=ro',uri=True)
texts=sorted([t for t, in c.execute('select content from memories order by source_id,chunk_index limit 1536')],key=lambda s:len(s.encode()))
c.close()
alias=read(b/'cuda/giga.json')['sha']
key=(b/'studios-giga/giga.key').read_text().strip()
def lane(pair):
 seq,n=pair
 with requests.Session() as s:
  s.trust_env=False
  for i in range(0,len(seq),n):
   batch=seq[i:i+n]
   r=s.post('http://127.0.0.1:18547/v1/embeddings',headers={'Authorization':'Bearer '+key},json={'model':alias,'input':batch,'encoding_format':'float'},timeout=60,allow_redirects=False)
   r.raise_for_status();data=orjson.loads(r.content)
   assert data['model']==alias and len(data['data'])==len(batch) and all(len(v['embedding'])==1024 for v in data['data'])
runs={}
with cf.ThreadPoolExecutor(8) as pool:
 for j in range(3):
  modes=[(1,32),(2,32),(4,16),(8,8),(4,32),(8,32)]
  random.Random(j).shuffle(modes)
  for w,n in modes:
   start=time.perf_counter()
   list(pool.map(lane,[(texts[k::w],n) for k in range(w)]))
   rate=round(len(texts)/(time.perf_counter()-start),1)
   runs.setdefault(f'{w}x{n}',[]).append(rate)
   print(j,w,n,rate,flush=True)
   P('kb-audit-1216/lanes.json').write_text(json.dumps(runs))
print({k:statistics.median(v) for k,v in runs.items()})
