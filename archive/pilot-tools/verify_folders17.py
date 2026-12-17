import sys;sys.stdout.reconfigure(encoding="utf-8")
from pathlib import Path
import json,collections
b=Path("F:/AI/Wenlan/wiki-stage")
docs=json.loads((b/'corpus-folders17/inventory.json').read_bytes())['docs']
jobs=json.loads((b/'digest-folders17/digest-jobs.json').read_bytes())
claims=collections.Counter(x["claim"]["source"] for x in map(json.loads,(b/'digest-v4/ledger-17a.jsonl').read_bytes().splitlines()) if 'claim'in x)
import hashlib
clips=collections.defaultdict(list)
for _,j in jobs:
 if True:
  for c in j['clips']:clips[c['doc']].append(c)
total=0
groups=collections.defaultdict(collections.Counter)
for i,d in enumerate(docs):
 g=d['path'].split('/')[1] if d['path'].startswith('knowledge-v3/') else d['path'].split('/')[0]
 if g not in ['superpowers','memory','skills','project-notes','changelogs']:continue
 groups[g]['docs']+=1
 cs=clips.get(i,[])
 if not cs:groups[g]['absent']+=1;continue
 d=docs[i];data=(b.parent/'studios'/d['path']).read_bytes()
 pos=0
 for c in sorted(cs,key=lambda x:x['lo']):
  assert c['lo']==pos and hashlib.sha256(data[pos:c['hi']]).hexdigest()==c['sha']
  pos=c['hi']
 assert pos==len(data)==d['bytes']
 total+=pos
 groups[g]['verified']+=1
print(groups,total)
for name in ['0bd8d27eb5f5','f671ddec43e7','9a0ea9a2564a','649dc73c35f7']:
 for i,v in enumerate(docs):
  if name in v['path']: print(v['path'],v['bytes'],sum(c['hi']-c['lo'] for c in clips[i]))

