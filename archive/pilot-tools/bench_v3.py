from pathlib import Path as P
import os,subprocess as sp,sqlite3,json,re,shutil,time,requests,sys,statistics,hashlib
b=P('F:/AI/Wenlan');data=b/'studios-giga';t=json.loads((b/'cuda/giga.json').read_bytes());url='http://127.0.0.1:17887/api';http=requests.Session();http.trust_env=False
base=b/'bench-v3';base.mkdir(exist_ok=True);vault=base/'fixture';vault.mkdir(exist_ok=True)
if not list(vault.glob('*.md')):
 paths=sorted((b/'studios/knowledge-v3').rglob('*.md'))
 sample=sorted([p for p in paths if 4500<p.stat().st_size<12500],key=lambda p:hashlib.sha256(p.name.encode()).hexdigest())[:172]
 for n in range(100):(vault/f'{n:04}.md').write_text(f'# Контроль документа {n}\nПодготовка базы студий: краткая пробная запись для сравнения работы пакетного импорта в локальном режиме. Номер {n}.','utf8')
 for n,p in enumerate(sample):shutil.copyfile(p,vault/f'{n+100:04}.md')
def run(s):
 global url
 seeded=s.startswith('seed')
 if seeded:url='http://127.0.0.1:17889/api'
 root=base/s;root.mkdir();dbp=root/'memorydb';dbp.mkdir()
 shutil.copyfile(data/'memorydb/giga-480m-v1',dbp/'giga-480m-v1')
 source=sqlite3.connect((base/('seed-null.db' if seeded else 'base1/memorydb/origin_memory.db')).as_uri()+'?mode=ro',uri=True)
 dest=sqlite3.connect(dbp/'origin_memory.db');source.backup(dest);source.close();dest.close()
 cfg=json.loads((data/'config.json').read_bytes());src=cfg['sources'][0].copy()
 src.update(id='obsidian-bench',path=str(vault),status='Paused',last_sync=None,file_count=0,memory_count=0,last_sync_errors=0,last_sync_error_detail=None)
 cfg['sources']=[src];(root/'config.json').write_text(json.dumps(cfg),'utf8');(root/'autostart.off').touch()
 env=dict(os.environ,WENLAN_DATA_DIR=str(root),WENLAN_HOME=str(base/'home'),HF_HOME=str(b/'models'),WENLAN_FLAT='1',WENLAN_TILED='1',WENLAN_PROFILE_BACKFILL='1',WENLAN_DB_CACHE_MIB='512',WENLAN_CUDA_LANES='4' if 'four' in s else '2',WENLAN_CUDA_BATCH='16' if 'four' in s else '32',WENLAN_GIGA=t['sha'],WENLAN_GIGA_TOKEN=(data/'giga.key').read_text().strip(),RAYON_NUM_THREADS='8',WENLAN_INGEST_PROFILE='1')
 if 'bulk' in s:env['WENLAN_BULK_INSERT']='1'
 if 'blob' in s:env['WENLAN_BINARY_BACKFILL']='1'
 if 'overlap' in s:env['WENLAN_OVERLAP']='1'
 exe=b/'cuda'/('pipeline2' if 'new' in s else 'pipeline')/'wenlan-server.exe'
 if seeded:
  _,version,lanes,chunk,cap,window,rep = s.split('-')
  exe=b/'cuda'/version/'wenlan-server.exe'
  env.update(WENLAN_CUDA_LANES=lanes,WENLAN_CUDA_BATCH=chunk,WENLAN_COMMIT_ROWS=cap,WENLAN_BINARY_BACKFILL='1')
  if window!='0':env['WENLAN_DOUBLE_BUFFER']=window
 log=root/'server.log'
 with log.open('wb') as f:
  p=sp.Popen([str(exe),'--data-dir',str(root),'--bind-addr',url.split('/')[2]],env=env,cwd=b,creationflags=sp.CREATE_NO_WINDOW,stdout=f,stderr=sp.STDOUT)
  health=None
  try:
   for _ in range(120):
    if p.poll()!=None:raise RuntimeError(('startup',p.returncode))
    try:h=http.get(url+'/health',timeout=2).json()
    except Exception:time.sleep(.3);continue
    assert P(h['data_root'])==root;health=h
    if http.get(url+'/status').json()['embedding_model']['state']=='ready':break
    time.sleep(.4)
   else:raise TimeoutError('ready')
   start=time.perf_counter()
   if seeded:stats=dict(files_found=272,errors=0)
   else:
    r=http.post(url+'/sources/obsidian-bench/sync',timeout=600);r.raise_for_status();stats=r.json()
   stored=time.perf_counter()-start
   db=sqlite3.connect((dbp/'origin_memory.db').as_uri()+'?mode=ro',uri=True)
   for _ in range(800):
    count,done=db.execute("select count(*),count(embedding) from memories").fetchone()
    if count==done:break
    time.sleep(.2)
   elapsed=time.perf_counter()-start
   digest=hashlib.sha256()
   for row in db.execute("select source_id,content,chunk_index,space from memories order by source_id,chunk_index"):digest.update(json.dumps(row).encode())
   print(s,stats['files_found'],stats['errors'],count,done,round(stored,3),round(elapsed,3),digest.hexdigest()[:16],flush=True)
   assert count==done and count>100 and not stats['errors']
   if 'repeat' in s:
    again=http.post(url+'/sources/obsidian-bench/sync',timeout=120).json()
    assert not again['errors'] and not again['ingested'] and again['skipped']==272,again
    assert db.execute('select count(*),count(embedding) from memories').fetchone()==(count,done)
    print('repeat OK',flush=True)
   db.close()
  finally:
   if health is not None and p.poll() is None:
    http.post(url+'/shutdown',headers={'x-wenlan-expected-root':health['data_root_identity']},timeout=40)
    p.wait(timeout=60)
 text=log.read_text('utf8',errors='ignore')
 for m in ['ingest-us','note-us','embed']:
  rows=[dict((k,int(v)) for k,v in re.findall(r'(\w+)=(\d+)',line)) for line in text.splitlines() if '['+m+']' in line and '=' in line]
  if m!='embed' and 'overlap' not in s:rows=rows[100:]
  if rows:print(m,len(rows),{k:sum(r.get(k,0) for r in rows)for k in rows[0]},flush=True)
for s in sys.argv[1:]:run(s)
