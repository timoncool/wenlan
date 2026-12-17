from pathlib import Path as P
import os,sqlite3,json,hashlib,re,time,shutil,requests,concurrent.futures as cf,threading,numpy as np
b=P('F:/AI/Wenlan');src=b/'studios-giga';stage=b/'studios-context';dst=stage/'memorydb/origin_memory.db'
db=sqlite3.connect(dst)
db.execute('create table if not exists studio_cards(rowid integer primary key,mid text not null,sid text not null,original text not null,excerpt text not null,vector blob not null)')
work=[]
def marker(txt):
 return re.sub(r'\s+',' ',txt).strip()
def anchor(x):
 return re.sub(r'(?m)^(?:#+|[-*])\s+','',x).strip()[:36]
for f in sorted((b/'studios/dialogs').glob('*.md')):
 txt=f.read_text('utf8')
 prefix='obsidian-studios::'+str(f)+'::'
 rows=db.execute('select rowid,id,source_id,content from memories where source_id>=? and source_id<? order by rowid',(prefix,prefix+'\uffff')).fetchall()
 if not rows:continue
 turns=re.split(r'(?m)^## (\d{4}-\d\d-\d\dT\S+) (Илья|assistant)\s*\n',txt)
 question='';chosen=set()
 for k in range(1,len(turns),3):
  stamp,role,t=turns[k:k+3];t=t.strip()
  if role=='Илья':question=t[:400]
  if len(t)<240 or len(t)>16000:continue
  if role=='assistant' and len(t)<420:continue
  line=next((anchor(line) for line in t.splitlines()[:6] if len(anchor(line))>=22),'')
  if not line:continue
  rec=next((row for row in rows if row[0] not in chosen and line in row[-1]),None)
  if not rec:continue
  chosen.add(rec[0])
  text=(('Вопрос: '+question+'\n') if role=='assistant' and question else '')+role+': '+t[:1050]
  work.append((*rec,'Claude Code '+stamp+'\n'+text,text))
print('turn cards',len(work),flush=True)
auth=(src/'giga.key').read_text().strip()
alias=json.loads((b/'cuda/giga.json').read_text())['sha']
local=threading.local()
def encode(data):
 if not hasattr(local,'http'):
  local.http=requests.Session();local.http.trust_env=False
 r=local.http.post('http://127.0.0.1:18547/v1/embeddings',json={'model':alias,'input':[s[-1] for s in data],'encoding_format':'float'},headers={'Authorization':'Bearer '+auth},timeout=90,allow_redirects=False)
 r.raise_for_status();res=r.json();assert res['model']==alias and len(res['data'])==len(data)
 for v,(rid,mid,sid,original,excerpt,_) in zip(sorted(res['data'],key=lambda y:y['index']),data):
  a=np.array(v['embedding'],dtype='f')
  if not (a.shape==(1024,) and np.isfinite(a).all() and np.linalg.norm(a)>0):
   if len(data)>1:yield from encode([(rid,mid,sid,original,excerpt,_)])
   else:print('rejected invalid vector',rid,a.shape,flush=True)
   continue
  yield rid,mid,sid,original,excerpt,(a/np.linalg.norm(a)).tobytes()
done=set(r[0] for r in db.execute('select rowid from studio_cards'))
work=[x for x in work if x[0] not in done]
work.sort(key=lambda x:len(x[-1]))
with cf.ThreadPoolExecutor(4) as ex:
 for k in range(0,len(work),512):
  with db:
   for rows in ex.map(lambda x:list(encode(x)),[work[i:i+16] for i in range(k,min(k+512,len(work)),16)]):db.executemany('insert or ignore into studio_cards values(?,?,?,?,?,?)',rows)

print('ready',db.execute('select count(*) from studio_cards').fetchone())
db.close()
