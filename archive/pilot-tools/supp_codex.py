from expand_local import *
selected=j.loads((meta/'codex.json').read_bytes());index={r['id']:r for r in selected};state=db('state_5.sqlite')
threads={i:(title,cwd,source,archived) for i,title,cwd,source,archived in state.execute('select id,title,cwd,source,archived from threads')}
hist=db('thread_history_1.sqlite')
covered=set(i for i, in hist.execute("select distinct thread_id from thread_items where item_type in ('userMessage','agentMessage')"))
stats=Counter()
for p in (home/'.codex/sessions').rglob('rollout-*.jsonl'):
 i=p.stem[-36:]
 if i in covered or i.startswith('01a26803-54c7'):continue
 title,cwd,source,arch=threads.get(i,('','','',0));labels=set(tags(title+' '+cwd));body=[]
 for l in p.open('rb'):
  if b'"message"' not in l:continue
  try:x=j.loads(l);e=x['payload']
  except:continue
  if x['type']!='response_item' or e.get('type')!='message' or e.get('role') not in ('user','assistant'):continue
  t='\n'.join(r.get('text','') for r in e.get('content',[]) if r.get('type') in ('input_text','output_text') and not r.get('text','').startswith(('# AGENTS.md instructions','<environment_context>','<permissions instructions>','<app-context>')))
  if '## My request:' in t:t=t.split('## My request:')[-1]
  if not t.strip():continue
  labels.update(tags(t[:60000]));body.append('## '+x.get('timestamp','')+' '+e['role']+'\n'+t)
 if not labels or not body:continue
 agent=source.startswith('{');cat='codex-agents' if agent else 'codex'
 files=write(cat,i,'Codex | '+', '.join(sorted(labels))+' | '+i,'\n\n'.join(body))
 index[i]=dict(id=i,agent=agent,archived=arch,topics=sorted(labels),messages=len(body),rollout=str(p),files=files)
 stats['fallback']+=1
miss=[x for x in j.loads((meta/'missing-codex.json').read_bytes()) if x['id'] not in index]
for r in miss:
 i=r['id'];title,first=state.execute('select title,first_user_message from threads where id=?',(i,)).fetchone()
 if first:write('codex-partial',i,'Только первое сообщение, нет полного диалога | '+i,first)
(meta/'codex-final.json').write_bytes(j.dumps(list(index.values())));(meta/'missing-final.json').write_bytes(j.dumps(miss))
print(stats,len(index),sum(not r['agent'] for r in index.values()),len(miss),sum(r['messages'] for r in index.values()))
