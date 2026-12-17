from expand_local import *
import io,zstandard as z,concurrent.futures as cf
out=meta/'rollout-evidence';out.mkdir(exist_ok=True)
def parse(arg):
 p,i,topics,kind=arg
 result=[];fallback=[];bad=0;seen=set()
 with io.BufferedReader(z.open(str(p),'rb') if p.suffix=='.zst' else p.open('rb'),1024*256) as f:
  for n,line in enumerate(f,1):
   if not any(s in line[:600] for s in [b'"item_completed"',b'"user_message"',b'"agent_message"',b'"message"']):continue
   try:x=j.loads(line);e=x['payload']
   except Exception:bad+=1;continue
   typ=e.get('type');dest=result
   if x['type']=='event_msg' and typ=='item_completed':
    e=e.get('item',{});role={'UserMessage':'user','AgentMessage':'assistant'}.get(e.get('type'))
    if not role:continue
    t='\n'.join(a.get('text','') for a in e.get('content',[]) if a.get('type') in ('Text','text'))
   elif x['type']=='event_msg' and typ in ('user_message','agent_message'):
    t=e.get('message','');role='user' if typ=='user_message' else 'assistant'
   elif x['type']=='response_item' and typ=='message' and e.get('role') in ('user','assistant'):
    role=e['role'];t='\n'.join(a.get('text','') for a in e.get('content',[]) if a.get('type') in ('input_text','output_text'));dest=fallback
   else:continue
   if not t:continue
   if role=='user':
    if '## My request:' in t:t=t.rsplit('## My request:',1)[1]
    elif t.lstrip().startswith(('# AGENTS.md instructions','<environment_context>','<permissions instructions>','<app-context>','<turn_aborted>','<subagent_notification>','<collaboration_mode>','<local-command-','<instructions>')):continue
   if not topics and role=='user':topics=tags(t[:20000])
   dest.append([n,x.get('timestamp',''),role,t,e.get('id')])
 if not topics:return dict(id=i,state='outside',bad=bad)
 ref={(a[2],' '.join(a[3].split())) for a in result}
 extra=[a for a in fallback if (a[2],' '.join(a[3].split())) not in ref]
 if not result:result=fallback;extra=[]
 def safe(rows):
  for a in rows:
   a[3]=sanitize(a[3])
   if a[3]:yield a
 result=list(safe(result));extra=list(safe(extra))
 if result or extra:(out/(i+'.json')).write_bytes(j.dumps(dict(turns=result,extra=extra)))
 return dict(id=i,state=kind,topics=topics,count=len(result),extra=len(extra),bad=bad)
if __name__=='__main__':
 selected={r['id']:r['topics'] for r in j.loads((meta/'codex-selected.json').read_bytes())}
 lost={r['id']:r['tags'] for r in j.loads((meta/'codex-unresolved.json').read_bytes())}
 state=db('state_5.sqlite');threads={r[0]:r[1:] for r in state.execute('select id,source,title,cwd from threads')}
 jobs=[];counts=Counter()
 for p in (home/'.codex/sessions').rglob('rollout-*.jsonl*'):
  if p.suffix not in ('.zst','.jsonl'):continue
  i=p.name.split('.')[0][-36:]
  src,title,cwd=threads.get(i,('','',''))
  if i.startswith('01a26803-54c7') or '"guardian"' in src or 'supervisor' in str(cwd).lower():counts['technical']+=1;continue
  k='selected' if i in selected else 'missing' if i in lost else 'candidate'
  if k=='candidate' and p.suffix!='.zst':continue
  jobs.append((p,i,selected.get(i) or lost.get(i) or tags((title or '')+' '+(cwd or '')),k))
 jobs.sort(key=lambda x:x[3]);print('jobs',len(jobs),counts,flush=True)
 with cf.ProcessPoolExecutor(8) as ex:
  rows=[]
  for a in ex.map(parse,jobs):
   rows.append(a)
   if len(rows)%50==0:print(len(rows),flush=True)
 (meta/'recovered.json').write_bytes(j.dumps(rows));print(Counter(a['state'] for a in rows),sum(a['bad'] for a in rows),flush=True)
