from expand_local import *
index={r['id']:r for r in j.loads((meta/'codex-final.json').read_bytes())}
hist=db('thread_history_1.sqlite')
def norm(t):return hashlib.sha256(' '.join(t.split()).encode()).digest()
def get(t):return t.split('## My request:')[-1].strip()
count=Counter();extra={}
for i,r in index.items():
 if not r.get('rollout'):continue
 ids=set();texts=Counter()
 for kind,raw in hist.execute("select item_type,item_json from thread_items where thread_id=? and item_type in ('userMessage','agentMessage')",(i,)):
  v=j.loads(raw);ids.add(v['id']);t=v.get('text','') if kind=='agentMessage' else '\n'.join(c.get('text','') for c in v.get('content',[]) if c.get('type')=='text')
  texts[norm(get(t))]+=1
 if not ids:continue
 count['compared_sessions']+=1
 turns=[];ordinals=[]
 for n,l in enumerate(P(r['rollout']).open('rb'),1):
  if b'"response_item"' not in l or b'"message"' not in l:continue
  try:x=j.loads(l);v=x['payload']
  except:count['invalid']+=1;continue
  role=v.get('role')
  if x.get('type')!='response_item' or v.get('type')!='message' or role not in ('user','assistant'):continue
  t=get('\n'.join(c.get('text','') for c in v.get('content',[]) if c.get('type') in ('input_text','output_text') and not c.get('text','').startswith(('# AGENTS.md instructions','<environment_context>','<permissions instructions>', '<app-context>','<turn_aborted>','<subagent_notification>','<collaboration_mode>','<local-command-'))))
  if not t:continue
  digest=norm(t)
  if v.get('id') in ids or texts[digest]>0:
   count['overlap']+=1;texts[digest]-=1;continue
  if role=='user' and t.startswith(('<','## Environment','You are Codex')):count['technical']+=1;continue
  count['extra_'+role]+=1;turns.append('## '+x['timestamp']+' '+role+'\n'+t);ordinals.append(n)
 if turns:
  files=write('codex-delta',i,'Дополнение JSONL | '+', '.join(r['topics'])+' | '+i,'\n\n'.join(turns))
  extra[i]={'lines':ordinals,'files':files}
(meta/'codex-delta.json').write_bytes(j.dumps(extra))
print(count,len(extra))
