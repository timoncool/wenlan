from pathlib import Path as P
import sys,os,json,time,subprocess,requests,sqlite3,statistics,concurrent.futures as cf,threading
b=P('F:/AI/Wenlan');log=b/'logs'
for _ in range(120):
 if list((b/'audit/studio-test').glob('run-*/report.md')):break
 time.sleep(5)
else:raise RuntimeError('control evaluation not done')
exe=P.home()/'.lmstudio/extensions/backends/llama.cpp-win-x86_64-nvidia-cuda13-avx2-2.86.0/llama-server.exe'
model=next((b/'models/compare/giga-test').glob('*-q8_0.gguf'))
db=sqlite3.connect((b/'snapshot/origin_memory.db').as_uri()+'?immutable=1',uri=True)
xs=[x[0] for x in db.execute('select content from memories order by id limit 1536 offset 138240')]
docs=sum([sorted(xs[i:i+128],key=lambda x:len(x.encode())) for i in range(0,len(xs),128)],[])
url='http://127.0.0.1:18549'
local=threading.local()
def request(batch):
 if not hasattr(local,'s'):
  local.s=requests.Session();local.s.trust_env=False
 r=local.s.post(url+'/v1/embeddings',json={'input':batch,'encoding_format':'float'},headers={'Authorization':'Bearer '+key},timeout=45)
 r.raise_for_status();v=r.json()['data'];assert len(v)==len(batch) and len(v[0]['embedding'])==1024
key=(b/'studios-giga/giga.key').read_text().strip()
for slots in (32,64,128):
 with (log/f'slots-{slots}.err').open('wb') as f:
  p=subprocess.Popen([str(exe),'-m',str(model),'--host','127.0.0.1','--port','18549','--embedding','--no-webui','-kvu','-cb','--pooling','mean','-ngl','99','-ot','^token_embd[.]weight$=CUDA0','-fa','on','-c','32768','-b','8192','-ub','8192','-np',str(slots),'-t','8','--no-warmup','--log-verbosity','2','--api-key-file',str(b/'studios-giga/giga.key')],stdout=f,stderr=f,creationflags=subprocess.CREATE_NO_WINDOW)
  try:
   for _ in range(120):
    if p.poll()!=None:break
    try:
     if requests.get(url+'/health',timeout=.8).ok:break
    except requests.RequestException:pass
    time.sleep(.1)
   request(docs[:32])
   for size,lanes in [(32,2),(slots,1),(slots,2),(16,4)]:
    if slots!=32 and size!=slots:continue
    rates=[]
    with cf.ThreadPoolExecutor(lanes) as pool:
     for rep in range(2):
      start=time.perf_counter()
      for k in range(0,len(docs),128):
       list(pool.map(request,[docs[m:m+size] for m in range(k,k+128,size)]))
      rates.append(round(len(docs)/(time.perf_counter()-start),1))
    print(slots,size,lanes,rates,flush=True)
  except Exception as e:print('error',slots,type(e).__name__,flush=True)
  finally:
   if p.poll()==None:p.terminate();p.wait(timeout=15)
