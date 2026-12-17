from collections import Counter
from pathlib import Path as P
import re,json,hashlib
b=P('F:/AI/Wenlan');s=b/'studios'
o=b/'wiki-stage/corpus-v2';ix=json.loads((o/'inventory.json').read_bytes());docs=ix['docs']
sets={a['doc'] for p in ix['packs'] for a in p['parts']}
order='dialogs codex memory skills releases issues pull-requests changelogs project-notes projects work pixoo agents drafts superpowers extra source-aliases'.split()
seen=set();lines=set();blocks=set();kinds=Counter();buckets=Counter();exts=Counter();pathcount=Counter();group=Counter();dups=Counter();dupbody=Counter();bdup=Counter();chars=Counter();stats=Counter()
for i in sorted(sets,key=lambda i:order.index(docs[i]['group']) if docs[i]['group'] in order else 100):
 d=docs[i];g=d['group'];raw=(s/d['path']).read_bytes();assert hashlib.sha256(raw).hexdigest()==d['sha']
 txt=raw.decode().replace('\r','')
 chars[g]+=len(txt);group[g]+=len(raw)
 match=re.search(r'(?m)^[A-Z]:\\[^\n]+',txt[:900])
 src=match[0].lower().replace('\\','/') if match else ''
 body=txt[match.end():].strip() if match and g in ('work','projects','source-aliases','pixoo','superpowers','extra') else txt.strip()
 sig=hashlib.sha256(body.encode()).digest()
 if sig in seen:dupbody[g]+=len(body.encode())
 seen.add(sig)
 if g in ('work','projects','source-aliases','pixoo','superpowers','extra'):
  name=P(src).name;exts[P(src).suffix or '?']+=len(raw)
  for tag,test in [('raw','/raw/' in src),('vendor',re.search(r'/(?:vendor|third.party|node_modules|external|vendored|deps)/',src)),('tests',re.search(r'/(?:tests?|fixtures?|__tests__)/',src)),('lock',name.endswith(('.lock','-lock.json','-lock.yaml'))),('docs',name.endswith(('.md','.txt','.rst'))),('data',name.endswith(('.json','.csv','.yaml','.toml','.yml'))),('other',True)]:
   if test:buckets[tag]+=len(raw);break
  pathcount['/'.join(src.split('/')[3:6])]+=len(raw)
 for line in raw.splitlines():
  if len(line)<60:continue
  key=hashlib.blake2s(line,digest_size=16).digest()
  if key in lines:dups[g]+=len(line)
  lines.add(key)
  if len(line)>2048:stats['long line >2k']+=len(line)
  if len(line)>100 and re.fullmatch(rb'[a-zA-Z0-9/+=]+',line):stats['base64-like']+=len(line)
 for block in body.split('\n\n'):
  bl=block.strip().encode()
  if len(bl)<100:continue
  key=hashlib.blake2s(bl,digest_size=16).digest()
  if key in blocks:bdup[g]+=len(bl)
  blocks.add(key)
def mb(c):return [(x,round(v/1e6,2))for x,v in c.most_common(14)]
print('docs,bytes,chars',len(sets),sum(group.values()),sum(chars.values()))
for key,c in [('body duplicates',dupbody),('identical lines>=60',dups),('identical paragraphs>=100',bdup),('type',buckets),('ext',exts),('paths',pathcount),('stats',stats)]:print(key,round(sum(c.values())/1e6,2),mb(c))
