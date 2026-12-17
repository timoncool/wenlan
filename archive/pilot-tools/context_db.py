from pathlib import Path as P
import os,sqlite3,json,hashlib,re,time,shutil,requests,concurrent.futures as cf,threading,numpy as np
b=P('F:/AI/Wenlan');src=b/'studios-giga';stage=b/'studios-context';dst=stage/'memorydb/origin_memory.db'
if not dst.exists():
 (stage/'memorydb').mkdir(parents=True,exist_ok=True)
 for f in ['person.key','autostart.off','config.json','giga.key','memorydb/giga-480m-v1','memorydb/giga-initialized']:shutil.copy2(src/f,stage/f)
 r=sqlite3.connect((src/'memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
 db=sqlite3.connect(dst);r.backup(db,pages=4096);r.close();db.close()
db=sqlite3.connect(dst)
db.execute('pragma cache_size=-524288')
db.execute('pragma temp_store=memory')
db.execute('pragma journal_mode=wal')
assert db.execute('select count(*) from memories where embedding is null').fetchone()[0]==0
print('backup ok',flush=True)
db.execute('create table if not exists studio_context(rowid integer primary key, description text, vector blob)')
db.execute('create table if not exists studio_sources(digest blob,rid integer primary key)')
if not db.execute('select 1 from studio_sources limit 1').fetchone():
 with db:
  db.executemany('insert into studio_sources values(?,?)',((hashlib.sha256(t.encode()).digest(),rid) for rid,t in db.execute('select rowid,content from memories')))
  db.execute('create index if not exists studio_sources_hash on studio_sources(digest)')
print('provenance ok',flush=True)
def label(path):
 clean=re.split(r'(?i)music-studios\\|superpowers\\|\\TEMP\\',path)[-1]
 return re.sub(r'[_\\/.:-]+',' ',clean)[:164]
work=[]
for f in (b/'studios/work').glob('*-0001.md'):
 txt=f.read_text('utf8').splitlines()
 if len(txt)<4:continue
 path=txt[1].strip();suffix=P(path).suffix.lower()
 if suffix not in ('.rs','.cpp','.ts','.tsx','.h','.py','.vue','.go','.md'):continue
 pathlabel=label(path)
 if suffix=='.rs':
  lines=[]
  for line in txt[2:]:
   if line.startswith('//!'):lines.append(line[3:].strip())
   elif line.strip() and lines:break
   elif line.strip() and not line.startswith('//'):break
  if not lines:continue
  overview=' '.join(lines)[:920]
 elif suffix=='.md':overview=' '.join(line.strip() for line in txt[2:16] if line.strip() and not line.startswith('!['))[:480]
 else:overview=' '.join(line.strip(' /*') for line in txt[2:14] if line.startswith(('//','/*',' *','# ')))[:420]
 if len(overview)<35:continue
 prefix='obsidian-studios::'+str(f)+'::'
 chunk=db.execute('select rowid,content,chunk_index from memories where source_id>=? and source_id<? order by chunk_index limit 4',(prefix,prefix+'\uffff')).fetchall()
 for rid,content,k in chunk:
  if k==0 and len(chunk)>1 and len(content)<160:continue
  if k>2 and suffix!='.rs':continue
  if k>2 and '//!' not in content:continue
  if db.execute('select 1 from studio_context where rowid=?',(rid,)).fetchone():continue
  cue=pathlabel+'\n'+overview
  work.append((rid,cue,cue+'\n'+content))
print('enrich',len(work),flush=True)
auth=(src/'giga.key').read_text().strip()
alias=json.loads((b/'cuda/giga.json').read_text())['sha']
local=threading.local()
def encode(data):
 if not hasattr(local,'http'):
  local.http=requests.Session();local.http.trust_env=False
 r=local.http.post('http://127.0.0.1:18547/v1/embeddings',json={'model':alias,'input':[s[2] for s in data],'encoding_format':'float'},headers={'Authorization':'Bearer '+auth},timeout=90,allow_redirects=False)
 r.raise_for_status();res=r.json();assert res['model']==alias and len(res['data'])==len(data)
 for v,(rid,cue,_) in zip(sorted(res['data'],key=lambda y:y['index']),data):
  a=np.array(v['embedding'],dtype='f');assert a.shape==(1024,) and np.isfinite(a).all() and np.linalg.norm(a)>0
  yield rid,cue,(a/np.linalg.norm(a)).tobytes()
work.sort(key=lambda x:len(x[2]))
with cf.ThreadPoolExecutor(4) as ex:
 for k in range(0,len(work),512):
  with db:
   for rows in ex.map(lambda x:list(encode(x)),[work[i:i+16] for i in range(k,min(k+512,len(work)),16)]):db.executemany('insert into studio_context values(?,?,?)',rows)
print('encoded',flush=True)
with db:
 db.execute('update memories set retrieval_cue=studio_context.description,embedding=studio_context.vector from studio_context where memories.rowid=studio_context.rowid and memories.retrieval_cue is null')
print('applied',db.execute('select count(*),count(embedding),count(retrieval_cue) from memories').fetchone(),flush=True)
db.close()
