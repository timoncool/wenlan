"""Offline one-time Claude Code export. No models or network."""
from pathlib import Path as P
import orjson as js, os, re, zipfile, hashlib, collections, time, sys, concurrent.futures
B=P('F:/AI/Wenlan'); T=P('D:/Projects/TEMP'); H=P.home(); C=H/'.claude'; S=B/'studios'; M=B/'audit'
patterns={
'YuE2':r'yue[- ._]?2|ю[эе][- ]?2|юэту|юешк|yue[- ]?studio',
'ACE-Step':r'ace[- _]?step|ace[- _]studio|эйс[- ]?ст[еэ]п|эйс[- ]?студи|hot[-_ ]?step',
'MiniMax':r'minimax[-_ .]*(?:music|studio)|music[- ]?3[- ]?studio|минимакс.{0,16}(?:муз|студ)|\bmm3\b',
'Dub Studio':r'dub[-_ ]?(?:studio|engine|tcpp|captions|core|server|asr|sep|ocr)|(?:даб|дубляж)[- ]?студи|студи.{0,8}дубляж|shorts-dub|game[-_]dub|drama-rs',
'Speech Studio':r'speech[-_ ]?(?:studio|server|engines|text|setup)|спич[- ]?студи|студи.{0,10}озвуч|qwentts\.cpp|omograph_context',
'Art Studio':r'\bart[-_ ]?studio|арт[-_ ]?студи|art-engine-sdcpp|art-server|артстуд',
'Bulka':r'\bbulka\b|булк[аиуойе]\b.{0,55}(?:трек|студи|strudel|звук|музык)|струдел.{0,40}булк',
'Dungeon Ultimate':r'dungeon[-_ ]?ultimate|open[-_ ]?dungeon|данж[ео]?н',
'Studio Hub':r'studio[-_ ]?hub|хаб.{0,10}студи',
'VideoSOS':r'video[-_ ]?sos|видео[- ]?сос',
'Live AI NPCs':r'live[-_ ]?(?:ai[-_ ]?)?npcs?|живые нпс',
'Studios':r'music[-_ ]?studios?|music-studio-core|audio\.cpp|transcribe\.cpp|bsroformer\.cpp|sceneworks-inference|foundation-music-lab|(?:музыкальн\w*|наши\w*|мо[ияё]\w*|все\w*|тр[её]х|общ\w*)\s+студи|студи[ияйюе]\w*.{0,28}(?:движ|релиз|музык|озвуч|вокал|хаб|таури)|studio[-_]iteration|studio-cluster'}
rx={k:re.compile(v,re.I) for k,v in patterns.items()}
def tags(t):return [k for k,v in rx.items() if v.search(t)]
mask=re.compile(r'(?i)(?:\b(?:sk[-_]|oc_sk_|github_pat_|gh[pousr]_|xox[baprs]-|AIza)[\w-]{12,}|\b\d{7,12}:[\w-]{32,}|(?:bearer\s+|[\w.-]*(?:password|passwd|api[_-]?key|access[_-]?token|secret|auth_token|private_key)\s*["\x27]?\s*[:=]\s*["\x27]?)[^\s"\x27,]{5,}|[a-z0-9_+/=-]{160,})')
def clean(t):
 t=re.sub(r'(?s)<(system-reminder|environment_context|ide_opened_file|ide_selection|local-command-stdout|developer_instructions)>.*?</\1>|-----BEGIN [^\n]*PRIVATE KEY-----.*?-----END [^\n]*PRIVATE KEY-----','',t)
 return mask.sub('[скрыто]',t.replace('\x00','')).strip()
def digest(x):return hashlib.sha256(x).hexdigest()
def save(group,key,header,body):
 files=[];start=0
 while start<len(body):
  end=min(len(body),start+56000)
  if end<len(body):end=max(body.rfind('\n',start+38000,end)+1,end if '\n' not in body[start+38000:end] else 0)
  path=P(group)/(key+'-%04d.md'%(len(files)+1))
  data=(header+'\n\n'+body[start:end]+'\n').encode('utf8'); dest=S/path
  dest.parent.mkdir(parents=True,exist_ok=True)
  if not dest.exists() or dest.read_bytes()!=data:dest.write_bytes(data)
  files.append([str(path),len(data),digest(data)]);start=end
 return files
def draft_parts(part):
 if part.get('type')!='tool_use' or part.get('name') not in ('Write','Edit','MultiEdit'):return
 args=part.get('input')
 if not isinstance(args,dict):return
 path=args.get('file_path') or args.get('path')
 if not path or not isinstance(path,str):return
 for edit in args.get('edits') or [args]:
  if isinstance(edit,dict):yield path,edit
def parse(f):
 p,rel,stream=f; stat=collections.Counter(); topic=collections.Counter(); msgs=[];paths=set();edits=[];seen=set()
 sid=rel.parts[1].split('.')[0]; child=len(rel.parts)>2
 topic.update(tags(str(rel.parts[0])))
 for line in stream:
  if not (b'"message"' in line or b'"customTitle"' in line):continue
  try:x=js.loads(line)
  except ValueError:stat['invalid']+=1;continue
  if not isinstance(x,dict):continue
  if x.get('customTitle'):topic.update(tags(x['customTitle']))
  role=x.get('type')
  if role not in ('assistant','user') or x.get('isMeta') or x.get('isCompactSummary'):continue
  u=x.get('uuid')
  if u and u in seen:continue
  seen.add(u)
  stamp=str(x.get('timestamp') or '')[:19]
  m=x.get('message') or {}; a=m.get('content',[]) if isinstance(m,dict) else []
  if isinstance(a,str):a=[{'type':'text','text':a}]
  if not isinstance(a,list):continue
  cwd=x.get('cwd') or ''
  if cwd:paths.add(cwd)
  for part in a:
   if not isinstance(part,dict):continue
   if part.get('type')=='tool_use':
    args=part.get('input') or {}
    if not isinstance(args,dict):continue
    path=args.get('file_path') or args.get('path') or ''
    if isinstance(path,str) and path:
     paths.add(path)
     if part.get('name') in ('Write','Edit','MultiEdit') and tags(path) and not re.search(r'(?i)(secret|\.env\b|credentials|\.pem|password|token\.|\.key$)',path):
      for path,edit in draft_parts(part):
       text=edit.get('content') or edit.get('new_string') or ''
       if text and isinstance(text,str):edits.append((stamp,path,text))
    elif part.get('name')=='Bash':
     cmd=args.get('command','')
     if isinstance(cmd,str) and re.search(r'(?i)music-studios[/\\]|superpowers[/\\](?:speech-studio|dub-studio|art-studio|yue2-studio|ace-studio|bulka)',cmd):topic.update(tags(cmd[:1600]))
    continue
   if part.get('type')!='text':continue
   t=part.get('text') or ''
   if not isinstance(t,str) or t.startswith(('<task-notification>','<local-command','<command-name>','<system-reminder>','<subagent_notification>')):continue
   t=clean(t)
   if not t:continue
   hit=tags(t);topic.update(hit);msgs.append((stamp,role,t,hit))
 for path in paths:topic.update(tags(path))
 record=dict(path=str(p),sid=sid,child=child,topics=dict(topic),stats=dict(stat),messages=len(msgs),files=[],edits=[],paths=sorted(q for q in paths if tags(q) and len(q)<320))
 if not topic or not msgs:return record
 group='agents' if child else 'dialogs'
 key=sid+('-'+digest(str(rel).encode())[:12] if child else '')
 header='# Claude Code | '+', '.join(k for k,v in topic.most_common())+' | '+sid+(' / '+rel.stem if child else '')
 body='\n\n'.join('## '+a+' '+('Илья' if r=='user' and not child else r)+'\n'+t for a,r,t,h in msgs)
 record['files']=save(group,key,header,body)
 if edits:
  record['edits']=save('drafts',key,header+'\nИзменения из истории Claude Code. Не обязательно вошли в актуальную версию.','\n\n'.join('## '+a+' '+path+'\n'+clean(t) for a,path,t in edits))
 return record
def scan(path):
 with path.open('rb') as st:return parse((path,path.relative_to(C/'projects'),st))
def histories():
 M.mkdir(exist_ok=True)
 seen=set(); files=list((C/'projects').glob('*/*.jsonl'))+list((C/'projects').glob('*/*/**/*.jsonl'))
 with (M/'history.jsonl').open('wb') as out, concurrent.futures.ThreadPoolExecutor(4) as pool:
  def add(row):
   seen.add(P(row['path']).name);out.write(js.dumps(row)+b'\n')
  for i,row in enumerate(pool.map(scan,files)):
   add(row)
   if i%100==0:out.flush();print(i,len(files),flush=True)
  for z in (H/'Downloads').glob('session-export*.zip'):
   with zipfile.ZipFile(z) as zip:
    for a in zip.namelist():
     if not a.endswith('.jsonl') or a=='transcript.jsonl' or P(a).name in seen:continue
     with zip.open(a) as st:add(parse((str(z)+'#'+a,P('export')/a,st)))
 print('done',len(seen))
if __name__=='__main__': histories()
