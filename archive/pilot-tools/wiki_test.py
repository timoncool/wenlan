from bench_v3 import *
root=base/'wiki-pilot'
repo=root/'example';rel='stress.rs';source=P('music-studios/speech-studio/crates/speech-text/src/stress.rs')
article=P('kb-audit-1216/Speech-Stress.md').read_text('utf8')
def api(method,path,payload=None):
 r=http.request(method,url+path,json=payload,timeout=90)
 if not r.ok:raise RuntimeError((r.status_code,r.text[:480]))
 return r.json()
if not root.exists():
 db=root/'memorydb';db.mkdir(parents=True)
 shutil.copyfile(data/'memorydb/giga-480m-v1',db/'giga-480m-v1')
 a=sqlite3.connect((base/'base1/memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
 c=sqlite3.connect(db/'origin_memory.db');a.backup(c);a.close();c.close()
 sp.run([str(b/'cuda/giga/giga_aux.exe'),str(db)],check=True)
 cfg=json.loads((data/'config.json').read_bytes());cfg['sources']=[]
 (root/'config.json').write_text(json.dumps(cfg),'utf8');(root/'autostart.off').touch()
 repo.mkdir();sp.run(['git','init','-q',str(repo)],check=True)
env=dict(os.environ,WENLAN_DATA_DIR=str(root),WENLAN_HOME=str(base/'home'),HF_HOME=str(b/'models'),WENLAN_FLAT='1',WENLAN_TILED='1',WENLAN_GIGA=t['sha'],WENLAN_GIGA_TOKEN=(data/'giga.key').read_text().strip())
url='http://127.0.0.1:17891/api'
if __name__=='__main__':
 with (root/'server.log').open('wb') as f:
  p=sp.Popen([str(b/'cuda/double/wenlan-server.exe'),'--data-dir',str(root),'--bind-addr','127.0.0.1:17891'],env=env,cwd=b,creationflags=sp.CREATE_NO_WINDOW,stdout=f,stderr=sp.STDOUT)
  for i in range(150):
   if p.poll()!=None:raise RuntimeError(p.returncode)
   try:h=api('GET','/health')
   except Exception:time.sleep(1);continue
   assert P(h['data_root'])==root
   if api('GET','/status')['embedding_model']['state']=='ready':break
   time.sleep(.5)
  shutil.copyfile(source,repo/rel)
  basis=[dict(repo_root=str(repo),path=rel,line_start=i,line_end=j) for i,j in [(3,11),(19,19),(194,208)]]
  r=api('POST','/pages',dict(title='Speech Studio · Как выбирается ударение',content=article+'\n\nМетка ревизии: ТЕСТРАННИЙ.',code_basis=basis))
  print(str(r)[:230],flush=True)
  (root/'create.json').write_text(json.dumps(r),'utf8')
  p.wait(timeout=1200)
