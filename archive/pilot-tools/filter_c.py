from expand_local import *
index=j.loads((meta/'codex-final.json').read_bytes())
delta=j.loads((meta/'codex-delta.json').read_bytes())
dbs=db('state_5.sqlite')
sources={i:a for i,a in dbs.execute('select id,source from threads')}
kept=[];drop=[];partial=[];added=0
for r in index:
 i=r['id'];source=sources.get(i,'')
 extra=delta.get(i,{'files':[]})
 if '"guardian"' in source or '"review"' in source or any('The following is the Codex' in (s/f).read_text('utf8') for f in r['files']):
  drop.extend(r['files']+extra['files']);continue
 if extra['files']:added+=len(extra['lines']);r['delta']=extra
 kept.append(r)
for r in j.loads((meta/'missing-final.json').read_bytes()):
 if '"guardian"' in sources.get(r['id'],'') or '"review"' in sources.get(r['id'],''):
  drop.extend(str(p.relative_to(s)) for p in (s/'codex-partial').glob(r['id']+'*.md'))
 else:partial.append(r)
(meta/'codex-selected.json').write_bytes(j.dumps(kept));(meta/'technical-exports.json').write_bytes(j.dumps(drop))
(meta/'codex-unresolved.json').write_bytes(j.dumps(partial))
print('retained',len(kept),'normal',sum(not r['agent'] for r in kept),'messages',sum(r['messages'] for r in kept),'db_only',sum(not r['rollout'] for r in kept),'delta rows',added,'unresolved',len(partial),'excluded files',len(drop),Counter(k for r in kept for k in r['topics']))
