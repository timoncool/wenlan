from expand_github import *
from collections import Counter,defaultdict
import sqlite3,hashlib,datetime as dt
home=P.home();temp=P.cwd();meta=b/'metadata';s=b/'documents'
meta.mkdir(exist_ok=True,parents=True)
patterns={'Pixoo':r'pixoo|пиксо[оу]|divoom','Art':r'\bart[-_ ]?studio|арт[-_ ]?студи|art-engine-sdcpp|art-server|артстуд','Speech':r'speech[-_ ]?studio|speech-server|спич[-_ ]?студи|speech-text|qwentts.cpp','YuE2':r'\byue[- ._]?2|ю[эе]2|yue[- ]?studio','MiniMax':r'minimax[-_ .]*(?:music|studio)|music[- ]?3[- ]?studio|минима[кх]с.{0,16}(?:муз|студ)|\bmm3\b','ACE':r'ace[- _]?step|ace[-_ ]studio|эйс[- ]?студи|hot[-_ ]?step','Dub':r'dub[-_ ]?(?:studio|engine|tcpp|captions|core|server|asr|sep|ocr)|даб[- ]?студи|game[-_ ]dub|drama-rs','VideoSOS':r'video[-_ ]?sos|видео[- ]?сос','Bulka':r'\bbulka\b|булк[аиуойе]\b.{0,55}(?:трек|студи|strudel|звук|музык)','Dungeon':r'dungeon[-_ ]?ultimate|open[-_ ]?dungeon|данж[ео]?н','Studio Hub':r'studio[-_ ]?hub|хаб.{0,10}студи','Studios':r'music[-_ ]?studios?|audio\.cpp|transcribe\.cpp|bsroformer\.cpp|studio[-_]iteration|музыкальн\w* студи|студии.{0,12}музык|dots[-_]?tts[-_]?studio|higgsaudio[-_]studio'}
rx={k:re.compile(v,re.I) for k,v in patterns.items()}
def tags(t):return [k for k,v in rx.items() if v.search(t)]
def sanitize(t):
 t=re.sub(r'(?is)<(?:system-reminder|environment_context|permissions instructions|INSTRUCTIONS|developer_instructions|ide_opened_file)>.*?</(?:system-reminder|environment_context|permissions instructions|INSTRUCTIONS|developer_instructions|ide_opened_file)>|-----BEGIN [^\n]*PRIVATE KEY-----.*?-----END [^\n]*PRIVATE KEY-----','',t)
 t=re.sub(r'(?im)^(?:.*?(?:authorization:|cookie:|password\s*[:=]|api[_-]?key\s*[:=]|access_token\s*[:=]|private_key\s*[:=]|secret\s*[:=]).*)$','[redacted]',t)
 return clean(t.replace('\x00','')).strip()
def write(cat,stem,head,content):
 out=s/cat;out.mkdir(exist_ok=True,parents=True)
 text=sanitize(content)
 if not text:return []
 paths=[]
 while text:
  n=len(text) if len(text)<=30000 else max(16000,text.rfind('\n',16000,30000))
  f=out/(stem+'-%04d.md'%(len(paths)+1))
  f.write_text('# '+sanitize(head)+'\n\n'+text[:n]+'\n','utf8');text=text[n:]
  paths.append(str(f.relative_to(s)))
 return paths
def db(file):return sqlite3.connect((home/'.codex'/file).as_uri()+'?mode=ro',uri=True,timeout=20)
def date(t):return dt.datetime.fromtimestamp(t/1000,dt.timezone.utc).isoformat()[:19]+'Z'
def codex():
 h=home/'.codex'
 state=db('state_5.sqlite')
 threads={i:(p,t,c,src,a) for i,p,t,c,src,a in state.execute('select id,rollout_path,title,cwd,source,archived from threads')}
 m=defaultdict(list);hints=defaultdict(set);paths={};seen=set();errors=Counter()
 for r in [h/'sessions',h/'archived_sessions']:
  for p in r.rglob('rollout-*.jsonl'):
   i=p.stem[-36:];paths[i]=str(p)
   if i.startswith('01a26803-54c7'):continue
   with p.open('rb') as f:
    for n,line in enumerate(f,1):
     if b'"event_msg"' not in line and b'"response_item"' not in line:continue
     try:x=j.loads(line);e=x['payload']
     except Exception:errors['invalid']+=1;continue
     if not isinstance(e,dict):continue
     if x['type']=='event_msg' and e.get('type') in ('user_message','agent_message'):
      t=e.get('message') or ''
      if isinstance(t,str) and t.strip():m[i].append((x.get('timestamp',''),e['type'],t,'rollout:'+str(n)))
     elif x['type']=='response_item' and e.get('type') in ('function_call','custom_tool_call'):
      arg=str(e.get('arguments') or e.get('input') or '')[:5000]
      if re.search(r'(?i)music-studios|pixoo-studio|superpowers[/\\]+(?:speech|art|dub|yue|mini|ace)',arg):hints[i].update(tags(arg))
 print('rollouts',len(paths),len(m),flush=True)
 hist=db('thread_history_1.sqlite');seen={i:Counter((r[1],r[2].strip()) for r in msgs) for i,msgs in m.items()}
 for i,stamp,kind,raw in hist.execute("select thread_id,created_at_ms,item_type,item_json from thread_items where item_type in ('userMessage','agentMessage') order by thread_id,rollout_ordinal"):
  if i.startswith('01a26803-54c7'):continue
  x=j.loads(raw)
  if kind=='userMessage':t='\n'.join(c.get('text','') for c in x.get('content',[]) if c.get('type')=='text');role='user_message'
  else:t=x.get('text','');role='agent_message'
  if not t.strip():continue
  if i in seen and seen[i][role,t.strip()]>0:seen[i][role,t.strip()]-=1;continue
  m[i].append((date(stamp),role,t,'history:'+x['id']))
 print('combined',len(m),flush=True)
 out=[];miss=[];count=Counter()
 for i in sorted(set(m)|set(threads)):
  if i.startswith('01a26803-54c7'):continue
  path,title,cwd,src,arch=threads.get(i,('','','','',0))
  if re.search(r'(?i)codex[-_ ]?supervisor|agent-supervisor[\\/].*codex',path):continue
  body=m.get(i,[])
  topics=set(tags((title or '')+' '+(cwd or '')))|hints[i]
  for _,_,t,_ in body:
   if len(t)<60000:topics.update(tags(t))
   else:topics.update(tags(t[:30000]+t[-30000:]))
  if not topics:continue
  if not body:miss.append(dict(id=i,tags=sorted(topics)));continue
  agent=src.startswith('{');cat='codex-agents' if agent else 'codex'
  if i in paths:body.sort(key=lambda r:r[0][:19])
  turns=[];last=None
  for ts,role,t,ref in body:
   if t.startswith(('# AGENTS.md instructions','<environment_context>')):continue
   if '## My request:' in t:t=t.split('## My request:')[-1]
   t=sanitize(t)
   if not t or (role,t)==last:continue
   last=(role,t);turns.append('## '+ts+' '+('Илья' if role=='user_message' else 'Codex')+'\n'+t)
  if not turns:continue
  files=write(cat,i,'Codex | '+', '.join(sorted(topics))+' | '+i,'\n\n'.join(turns))
  out.append(dict(id=i,agent=agent,archived=arch,topics=sorted(topics),messages=len(turns),rollout=paths.get(i),files=files))
  count.update(topics)
 (meta/'codex.json').write_bytes(j.dumps(out));(meta/'missing-codex.json').write_bytes(j.dumps(miss))
 print('selected',len(out),'main',sum(not r['agent'] for r in out),'only_db',sum(not r['rollout'] for r in out),'missing titles',len(miss),count,errors,flush=True)
if __name__=='__main__':codex()
