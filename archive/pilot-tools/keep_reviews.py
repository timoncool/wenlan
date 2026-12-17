from expand_local import *
src={i:v for i,v in db('state_5.sqlite').execute('select id,source from threads')}
allrows=j.loads((meta/'codex-final.json').read_bytes());kept=j.loads((meta/'codex-selected.json').read_bytes())
deltas=j.loads((meta/'codex-delta.json').read_bytes())
for r in allrows:
 if src.get(r['id'])!='{"subagent":"review"}' or any(k['id']==r['id'] for k in kept):continue
 i=r['id'];new=[]
 for fname in r['files']:
  file=meta/'excluded-technical'/(fname.replace('\\','_')+'.excluded')
  if not file.is_file():continue
  doc=file.read_text('utf8')
  if 'The following is the Codex' in doc:continue
  target=s/'codex-reviews'/file.name.split('_',1)[-1].removesuffix('.excluded')
  target.parent.mkdir(exist_ok=True);target.write_text(doc,'utf8');new.append(str(target.relative_to(s)))
 if new:r['files']=new;r['review']=True;kept.append(r)
(meta/'codex-selected.json').write_bytes(j.dumps(kept))
print(len(kept),sum(r['messages'] for r in kept),sum(not r.get('rollout') for r in kept),sum(1 for r in kept if r.get('review')))
print(Counter(k for r in kept for k in r['topics']))
