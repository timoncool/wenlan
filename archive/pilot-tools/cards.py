from pathlib import Path as P
import os,sqlite3,json,hashlib,re,time,shutil,requests,concurrent.futures as cf,threading,numpy as np
b=P('F:/AI/Wenlan');src=b/'studios-giga';stage=b/'studios-context';dst=stage/'memorydb/origin_memory.db'
db=sqlite3.connect(dst)
db.execute('create table if not exists studio_cards(rowid integer primary key,mid text not null,sid text not null,original text not null,excerpt text not null,vector blob not null)')
files={b/'studios'/parts[0][0]:path for path,h,parts in json.loads((b/'audit/work.json').read_bytes()) if parts}
files[b/'studios/projects/studio-contract.md']='music-studios/CONTRACT.md'
work=[]
for f,path in files.items():
 suffix=P(path).suffix.lower()
 if suffix not in ('.rs','.cpp','.ts','.tsx','.h','.py','.vue','.go','.md'):continue
 txt=f.read_text('utf8').splitlines()
 pathlabel=re.split(r'(?i)music-studios[\\/]|superpowers[\\/]|\\TEMP\\',path)[-1]
 title=re.sub(r'[-_./\\:]+',' ',pathlabel)[:190]
 groups=[]
 if suffix=='.md':
  for section in re.split(r'(?m)(?=^#{1,3}\s+)', '\n'.join(txt if 'CONTRACT.md' in path else txt[2:]))[:12]:
   if len(section.strip())>75:groups.append(section.strip()[:1350])
 else:
  lines=[]
  for line in txt[2:]:
   if line.lstrip().startswith(('//!','///','//','/*',' *','* ','# ')):lines.append(line.strip())
   elif line.strip():break
  if len(' '.join(lines))>50:groups.append('\n'.join(lines)[:1650])
 if not groups:continue
 prefix='obsidian-studios::'+str(f)+'::'
 chunks=db.execute('select rowid,id,source_id,content from memories where source_id>=? and source_id<? order by rowid',(prefix,prefix+'\uffff')).fetchall()
 for group in groups:
  keys=[l.strip()[:48] for l in group.splitlines() if len(l.strip())>16][:4]
  rec=next((row for key in keys for row in chunks if key in row[-1]),None)
  if rec is None or db.execute('select 1 from studio_cards where rowid=?',(rec[0],)).fetchone():continue
  text=title+'\n'+re.sub(r'(?m)^//[!/]? *','',group)
  work.append((*rec,pathlabel+'\n'+group,text))
print('source cards',len(work),flush=True)
auth=(src/'giga.key').read_text().strip()
alias=json.loads((b/'cuda/giga.json').read_text())['sha']
local=threading.local()
def encode(data):
 if not hasattr(local,'http'):
  local.http=requests.Session();local.http.trust_env=False
 r=local.http.post('http://127.0.0.1:18547/v1/embeddings',json={'model':alias,'input':[s[-1] for s in data],'encoding_format':'float'},headers={'Authorization':'Bearer '+auth},timeout=90,allow_redirects=False)
 r.raise_for_status();res=r.json();assert res['model']==alias and len(res['data'])==len(data)
 for v,(rid,mid,sid,original,excerpt,_) in zip(sorted(res['data'],key=lambda y:y['index']),data):
  a=np.array(v['embedding'],dtype='f');assert a.shape==(1024,) and np.isfinite(a).all() and np.linalg.norm(a)>0
  yield rid,mid,sid,original,excerpt,(a/np.linalg.norm(a)).tobytes()
work.sort(key=lambda x:len(x[-1]))
with cf.ThreadPoolExecutor(4) as ex:
 for k in range(0,len(work),512):
  with db:
   for rows in ex.map(lambda x:list(encode(x)),[work[i:i+16] for i in range(k,min(k+512,len(work)),16)]):db.executemany('insert or ignore into studio_cards values(?,?,?,?,?,?)',rows)

print('ready',db.execute('select count(*) from studio_cards').fetchone())
db.close()
