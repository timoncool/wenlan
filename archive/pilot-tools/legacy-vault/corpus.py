from pathlib import Path as P
import os,sys,sqlite3,re,hashlib,zipfile,collections,time,orjson as j
H=P.home(); R=P('D:/Projects'); T=R/'TEMP'; V=P('F:/AI/SwarmVault-Vault'); B=V/'library'; B.mkdir(exist_ok=True)
def ro(p):return sqlite3.connect(p.as_uri()+'?mode=ro',uri=True)
def digest(s):return hashlib.sha256(s.encode()).hexdigest()
def txt(a):
 if isinstance(a,str):return a
 return '\n'.join(x.get('text','') or '' for x in (a or []) if isinstance(x,dict) and x.get('type') in ('text','input_text','output_text'))
mask=re.compile(r'(?i)(?:\b(?:sk[-_]|oc_sk_|github_pat_|ghp_|xox[baprs]-|AIza)[\w-]{12,}|(?:bearer\s+|[\w.-]*(?:password|passwd|api[_-]?key|access[_-]?token|secret|auth_token)\s*["\x27]?\s*[:=]\s*["\x27]?)[^\s"\x27,]{5,}|[a-z0-9_+/=-]{160,})')
def clean(s):
 if not s:return ''
 if s.startswith(('# AGENTS.md instructions','<environment_context>','<task-notification>','<local-command','<command-name>','<turn_aborted>','<system-reminder>','<subagent_notification>','<permissions instructions>','<user_instructions>','<collaboration_mode>','<app-context>')):return ''
 s=re.sub(r'(?s)<(system-reminder|environment_context|ide_opened_file|ide_selection|local-command-stdout|developer_instructions)>.*?</\1>','',s)
 return mask.sub('[скрыто]',s).replace('\0','').strip()
def init():
 global db,seen,counts
 db=sqlite3.connect(B/'memory.sqlite',timeout=60);db.executescript('''pragma journal_mode=wal; pragma synchronous=normal;
 create table if not exists src(id text primary key,kind text,name text,path text,stamp text);
 create table if not exists part(id integer primary key,src text,seq int,role text,body text,hash text,unique(src,hash));
 create index if not exists srcpart on part(src);
 create virtual table if not exists search using fts5(body,content=part,content_rowid=id);
 create trigger if not exists addpart after insert on part begin insert into search(rowid,body) values(new.id,new.body);end;
 create trigger if not exists delpart after delete on part begin insert into search(search,rowid,body) values('delete',old.id,old.body);end;''')
 seen=dict(db.execute('select id,stamp from src'));counts=collections.Counter()
def save(i,k,name,path,items,stamp=''):
 if stamp and seen.get(i)==stamp:return
 a=[];sub=[];n=0
 def flush():
  nonlocal sub,n
  if sub:
   t='\n'.join(sub);a.append((i,len(a)+1,'text',t,digest(t)));sub=[];n=0
 for role,s in items:
  s=clean(s)
  if not s:continue
  if role in ('user','human'):s='Я: '+s
  elif role=='assistant':s='Ответ: '+s
  for line in s.splitlines():
   if not line.strip():continue
   for pos in range(0,len(line),1450):
    l=line[pos:pos+1450]
    if n+len(l)>1500:flush()
    n+=len(l)+1;sub.append(l)
 flush()
 if not a:counts[k+' empty']+=1;return
 db.execute('delete from part where src=?',(i,))
 db.execute('insert or replace into src values(?,?,?,?,?)',(i,k,clean(name or '')[:160] or a[0][3][:100],str(path),stamp))
 db.executemany('insert or ignore into part(src,seq,role,body,hash) values(?,?,?,?,?)',a);seen[i]=stamp;counts[k]+=1
 if sum(counts.values())%80==0:db.commit();print(counts,flush=True)
def stamp(f):return str(f.stat().st_size)+':'+str(f.stat().st_mtime_ns)
def chat(lines,mode):
 for l in lines:
  try:x=j.loads(l)
  except Exception:counts['invalid lines']+=1;continue
  if mode=='Claude':
   if x.get('isMeta') or x.get('isCompactSummary') or x.get('type') not in ('assistant','user'):continue
   m=x.get('message') or {}
  else:
   m=x.get('payload') or {}
   if x.get('type')!='response_item' or m.get('type')!='message' or m.get('phase')=='commentary':continue
  if m.get('role') in ('assistant','user'):yield m['role'],txt(m.get('content'))
def imports():
 for f in (H/'.claude/projects').glob('*/*.jsonl'):
  i='claude:'+f.stem
  if seen.get(i)!=stamp(f):
   with f.open('rb') as g:save(i,'Claude','',f,chat(g,'Claude'),stamp(f))
 for f in (H/'Downloads').glob('session-export*.zip'):
  with zipfile.ZipFile(f) as z:
   a=[x for x in z.namelist() if re.fullmatch('[0-9a-f-]{36}.jsonl',x)]
   if not a:continue
   i='claude:'+a[0][:-6]
   if i not in seen:save(i,'Claude ZIP','',f,chat(z.open(a[0]),'Claude'),stamp(f))
 db.commit();print('Claude',counts,flush=True)
 c=ro(H/'.codex/state_5.sqlite')
 threads={i:(n,p,w,u) for i,n,p,w,u in c.execute("select id,title,rollout_path,cwd,updated_at from threads where source in ('vscode','cli','appServer')")}
 hist=ro(H/'.codex/thread_history_1.sqlite')
 def messages(i):
  for typ,data in hist.execute("select item_type,item_json from thread_items where thread_id=? and item_type in ('userMessage','agentMessage') order by rollout_ordinal",(i,)):
   m=j.loads(data)
   if typ=='userMessage':yield 'user',txt(m.get('content'))
   elif m.get('phase')!='commentary':yield 'assistant',m.get('text')
 for i,(n,p,w,u) in threads.items():
  key='codex:'+i
  if seen.get(key)==str(u):continue
  if P(p).is_file():
   with open(p,'rb') as g:save(key,'Codex',n,p,chat(g,'Codex'),str(u))
  else:save(key,'Codex',n,str(H/'.codex/thread_history_1.sqlite')+'#'+i,messages(i),str(u))
 db.commit();print('Codex',len(threads),counts,flush=True)
 cass=H/'AppData/Roaming/coding-agent-search/coding-agent-search/data/agent_search.db'
 if cass.exists() and P(str(cass)+'-wal').stat().st_size<=32:
  ca=sqlite3.connect(cass.as_uri()+'?immutable=1',uri=True)
  for cid,p in ca.execute("select conversations.id,source_path from conversations join agents on agents.id=agent_id where slug='codex'"):
   i=P(p).stem[-36:]
   if i in threads and 'codex:'+i not in seen:
    save('codex:'+i,'Codex CASS',threads[i][0],str(cass)+'#'+str(cid),ca.execute("select role,content from messages where conversation_id=? and role in ('user','assistant') order by idx",(cid,)),str(threads[i][3]))
 (B/'missing-codex.txt').write_text('\n'.join(i for i in threads if 'codex:'+i not in seen))
 f=H/'.local/share/opencode/opencode.db';oc=ro(f)
 def ocmsgs(i):
  for typ,d,p in oc.execute("select m.type,m.data,p.data from session_message m left join session_part p on p.message_id=m.id and p.type='text' where m.session_id=? and m.type in ('user','assistant') order by m.seq,p.ordinal",(i,)):
   if typ=='user':
    m=j.loads(d);yield 'user',m.get('metadata',{}).get('displayText') or m.get('text')
   elif p:yield 'assistant',j.loads(p).get('text')
 for i,n,u in oc.execute('select id,title,time_updated from session_v2 where parent_id is null'):save('oc:'+i,'OpenCode',n,str(f)+'#'+i,ocmsgs(i),str(u))
 for f in (H/'.lmstudio/conversations').glob('*.json'):
  d=j.loads(f.read_bytes());items=[]
  for m in d['messages']:
   if m.get('versions'):
    x=m['versions'][m.get('currentlySelected') or 0];items.append((x['role'],txt(x.get('content'))))
  save('lm:'+f.stem,'LM Studio',d.get('name'),f,items,stamp(f))
 for f in sorted((H/'Downloads/claude-export').glob('*.zip')):
  if not f.name.startswith(('projects','conversations','memories')):continue
  with zipfile.ZipFile(f) as z:
   for a in z.namelist():
    d=j.loads(z.read(a))
    if f.name.startswith('conversations'):
     print(f.name,len(d),flush=True)
     for x in d:
      i='web:'+x['uuid']
      if i in seen and seen[i]!=stamp(f):print('Repeated UUID',i);continue
      save(i,'Claude Web',x['name'],str(f)+'#'+x['uuid'],[(m['sender'],m.get('text') or txt(m.get('content'))) for m in x['chat_messages']],stamp(f))
    elif f.name.startswith('projects'):
     save('webproject:'+d['uuid'],'Claude Projects',d['name'],str(f)+'#'+a,[('',d.get(k)) for k in ('name','description','prompt_template')]+[('',x.get('content')) for x in d.get('docs',[])],stamp(f))
    else:save('mem:'+a,'Claude Memory','Память Claude',f,[('',j.dumps({k:d[k] for k in d if k!='account_uuid'}).decode())],stamp(f))
    del d
  db.commit();print(f,counts,flush=True)
if __name__=='__main__':
 init();imports();db.commit();print(db.execute('select kind,count(distinct src),count(*) from src join part on src.id=part.src group by kind').fetchall())
