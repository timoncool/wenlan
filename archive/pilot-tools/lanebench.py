from pathlib import Path
exec(Path('kb-audit-1216/compare_gpu.py').read_text().split('sessions=')[0].replace('limit 1024','limit 4096'))
import subprocess,statistics,json,random
sessions=[]
def mem():
 return int(subprocess.check_output(['nvidia-smi','--query-gpu=memory.free','--format=csv,noheader,nounits']).splitlines()[0])
def run(lane,jobs):
 for d in jobs:
  v=sessions[lane].run(None,d)[0][:,0].copy()
  assert np.isfinite(v).all()
sets={}
for n in [4,8,16,32,64]:
 batches=[]
 for start in range(0,len(tokens),n):
  seq=tokens[start:start+n];size=max(len(t.ids) for t in seq)
  ids=np.zeros((len(seq),size),dtype=np.int64)
  for row,t in enumerate(seq):ids[row,:len(t.ids)]=t.ids
  batches.append(dict(input_ids=ids,attention_mask=(ids!=0).astype(np.int64),token_type_ids=np.zeros_like(ids)))
 sets[n]=batches
results=[]
def test(w,n,count):
 jobs=sets[n][:count//n]
 with concurrent.futures.ThreadPoolExecutor(w) as ex:
  list(ex.map(lambda i:run(i,jobs[i:i+1]),range(w)))
  t=time.perf_counter()
  list(ex.map(lambda i:run(i,jobs[i::w]),range(w)))
  r=round(count/(time.perf_counter()-t))
 results.append([w,n,r,count,mem()])
 print(*results[-1],flush=True)
 (b/'audit/bench.json').write_text(json.dumps(results))
for w in [1,2,3,4,6,8,10]:
 while len(sessions)<w and mem()>4000:sessions.append(create())
 if len(sessions)<w:break
 for n in [16,8,32,4,64]:
  if mem()>3200:test(w,n,2048)
best=sorted(results,key=lambda r:-r[2])[:5]
for i in range(3):
 random.Random(i).shuffle(best)
 for w,n,*_ in best:test(w,n,4096)
print('median',sorted([(statistics.median([r for a,c,r,k,_ in results if a==w and c==n and k==4096]),w,n) for w,n,*_ in best],reverse=True))
