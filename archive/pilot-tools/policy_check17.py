import sys;sys.stdout.reconfigure(encoding="utf-8")
from pathlib import Path
import json,collections
b=Path("F:/AI/Wenlan/wiki-stage")
docs=json.loads((b/'corpus-v2/inventory.json').read_bytes())['docs']
jobs=json.loads((b/'digest-policy-17/digest-jobs.json').read_bytes())
claims=collections.Counter(x["claim"]["source"] for x in map(json.loads,(b/'digest-v4/ledger-17a.jsonl').read_bytes().splitlines()) if 'claim'in x)
import hashlib
clips=collections.defaultdict(list)
for _,j in jobs:
 if j['kind']=='procedures':
  for c in j['clips']:clips[c['doc']].append(c)
total=0
for i,cs in clips.items():
 d=docs[i];data=(b.parent/'studios'/d['path']).read_bytes()
 pos=0
 for c in sorted(cs,key=lambda x:x['lo']):
  assert c['lo']==pos and hashlib.sha256(data[pos:c['hi']]).hexdigest()==c['sha']
  pos=c['hi']
 assert pos==len(data)==d['bytes']
 total+=pos
print(len(clips),total)
for name in ['0bd8d27eb5f5','f671ddec43e7','9a0ea9a2564a','649dc73c35f7']:
 for i,v in enumerate(docs):
  if name in v['path']: print(v['path'],v['bytes'],sum(c['hi']-c['lo'] for c in clips[i]))

