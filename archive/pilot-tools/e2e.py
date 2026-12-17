import json,sqlite3,subprocess,time,shutil,os,sys,urllib.request,statistics
from pathlib import Path
b=Path('F:/AI/Wenlan')
url='http://127.0.0.1:17878/api/'
src=b/'snapshot/origin_memory.db'
conn=sqlite3.connect(src.as_uri()+'?immutable=1',uri=True)
kasya=bool(os.getenv('WENLAN_KASYA_DIR'))
ids=[r[0] for r in conn.execute('select id from memories '+('' if kasya else 'where embedding is null ')+'order by id limit 10240')][127::128]
def get():
 return json.load(urllib.request.urlopen(url+'health',timeout=3))
def test(key):
 w,n,trial=key.split('-')
 root=b/('test-'+key);d=root/'memorydb';d.mkdir(parents=True)
 for f in ['person.key','autostart.off','config.json']:shutil.copy2(b/'trial-gpu'/f,root/f)
 path=d/src.name;shutil.copyfile(src,path)
 if kasya:(d/'kasya-150m-v1').touch()
 env=dict(os.environ,WENLAN_DATA_DIR=str(root),WENLAN_HOME=str(root/'home'),HF_HOME=str(b/'models'),ORT_DYLIB_PATH=str(b/'cuda/onnxruntime.dll'),WENLAN_CUDA_BATCH=n,WENLAN_CUDA_LANES=w,RAYON_NUM_THREADS='8')
 env['PATH']=str(b/'cuda')+';'+env['PATH']
 with (root/'server.log').open('wb') as log:
  p=subprocess.Popen([str(b/'cuda/wenlan-server.exe'),'--data-dir',str(root),'--bind-addr','127.0.0.1:17878'],env=env,cwd=root,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
  for _ in range(150):
   if p.poll()!=None:raise RuntimeError(p.returncode)
   try:h=get();break
   except OSError:time.sleep(.2)
  else:raise RuntimeError('health')
  assert Path(h['data_root'])==root
  try:
   if kasya:
    for _ in range(300):
     if (d/'kasya-initialized').exists():break
     time.sleep(.1)
    assert (d/'kasya-initialized').exists()
   c=sqlite3.connect(path.as_uri()+'?mode=ro',uri=True,timeout=3)
   start=time.perf_counter();stamps=[];i=0
   while i<len(ids) and time.perf_counter()-start<75:
    if c.execute('select embedding is not null from memories where id=?',(ids[i],)).fetchone()[0]:
     stamps.append(time.perf_counter()-start);i+=1
     if i in (1,8,24,48,80):print(key,i*128,round(stamps[-1],3),flush=True)
     if i>=int(os.getenv('TEST_BATCHES','32')) and stamps[-1]-stamps[3]>float(os.getenv('TEST_SECONDS','14')):break
    else:
     if not i and time.perf_counter()-start>30:break
     time.sleep(.04)
   c.close()
   if i<6:raise RuntimeError('no sustained GPU writes')
   print('RESULT',key,round(128*(i-4)/(stamps[-1]-stamps[3]),2),flush=True)
   for text in ['omograph_context','автоматическая расстановка ударений в русском тексте','split voices from music']:
    req=urllib.request.Request(url+'search',data=json.dumps({'query':text,'limit':10}).encode(),headers={'Content-Type':'application/json'})
    v=json.load(urllib.request.urlopen(req,timeout=30))
    print('recall',text,len(v['results']),v['took_ms'],flush=True)
  finally:
   urllib.request.urlopen(urllib.request.Request(url+'shutdown',method='POST',headers={'x-wenlan-expected-root':h['data_root_identity']}),timeout=10).read()
   p.wait(timeout=60)
for key in sys.argv[1:]:test(key)
