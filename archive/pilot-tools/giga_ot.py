from pathlib import Path as P
import subprocess,time,os,sys,requests,psutil,json,numpy as np,sqlite3
b=P('F:/AI/Wenlan')
exe=P.home()/'.lmstudio/extensions/backends/llama.cpp-win-x86_64-nvidia-cuda13-avx2-2.86.0/llama-server.exe'
f=next((b/'models/compare/giga-test').glob('*-'+sys.argv[1]+'.gguf'))
db=sqlite3.connect((b/'snapshot/origin_memory.db').as_uri()+'?immutable=1',uri=True)
docs=[x[0] for x in db.execute('select content from memories where length(content) between 120 and 680 order by id limit 512')]
base='http://127.0.0.1:18549'
sess=requests.Session();sess.trust_env=False
ref=None
for item in ['8:on','8:ot']:
 n,poll=item.split(':')
 path=b/'logs'/('threads-'+sys.argv[1]+n+'-'+poll+'.log')
 with path.open('wb') as log:
  proc=subprocess.Popen([str(exe),'-m',str(f),'--alias','probe','--host','127.0.0.1','--port','18549','--embedding','--no-webui','-kvu','-cb','--pooling','mean','-ngl','99','-fa','on','-c','32768','-b','8192','-ub','8192','-np','32','-t',n,'-tb',n,'--no-warmup','--log-verbosity','5']+(['--poll','0','--poll-batch','0'] if poll=='off' else (['-ot','^token_embd[.]weight$=CUDA0'] if poll=='ot' else [])),stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
  try:
   for _ in range(100):
    if proc.poll()!=None:raise RuntimeError('llama')
    try:
     if sess.get(base+'/health',timeout=1).ok:break
    except requests.RequestException:pass
    time.sleep(.1)
   def enc(xs):
    r=sess.post(base+'/v1/embeddings',json={'input':xs,'encoding_format':'float','model':'probe'},timeout=40);r.raise_for_status()
    v=r.json();assert v['model']=='probe'
    return np.array([x['embedding'] for x in sorted(v['data'],key=lambda x:x['index'])])
   a=enc(docs[:32])
   if ref is None:ref=a
   print('cos',np.min((ref*a).sum(1)),flush=True)
   ps=psutil.Process(proc.pid)
   for j in range(3):
    ps.cpu_percent();t=time.perf_counter()
    for k in range(0,len(docs),32):enc(docs[k:k+32])
    print(sys.argv[1],item,j,'docs/s',round(len(docs)/(time.perf_counter()-t),2),'CPU%',round(ps.cpu_percent()/psutil.cpu_count(),2),flush=True)
  finally:
   if proc.poll()==None:proc.terminate();proc.wait(timeout=10)
