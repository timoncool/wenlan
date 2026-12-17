from pathlib import Path
from collections import defaultdict,Counter
import re,json
base=Path('F:/AI/Wenlan')
stage=base/'wiki-stage'
pages=json.loads((stage/'pages-17c/preview.json').read_bytes())['pages']
rows={row['id']:row for line in (stage/'digest-v4/ledger-17a.jsonl').read_bytes().splitlines() if 'id' in (row:=json.loads(line))}
active={i for p in pages for i in p['claims'] if i in rows}
paths={'knowledge-v3/'+s.replace('\\','/'):r['path'] for r in json.loads((base/'expanded/metadata/local-files.json').read_bytes())for s in r.get('files',[])}
def tokens(s):
    return {x for x in re.findall(r'(?<![\w])([a-zA-Z][a-zA-Z0-9_]{8,})\b',s,re.ASCII) if '_' in x or re.search('[a-z][A-Z]',x)}
markers={i:tokens(' '.join(rows[i]['quotes']))&tokens(rows[i]['claim']['text']) for i in active}
targets=set.union(*markers.values())
seen=defaultdict(set)
for e in json.loads((stage/'corpus-v2/inventory.json').read_bytes())['docs']:
    path=e['path']
    if not path.startswith(('work/','knowledge-v3/code/')):continue
    txt=(base/'studios'/path).read_text('utf8')
    raw=paths.get(path,'\n'.join(txt.splitlines()[:2]) if path.startswith('work/') else '').lower().replace('\\','/')
    match=re.search(r'/music-studios/([a-z0-9.-]+)/',raw)
    if not match or any(z in raw for z in ('/third_party/','/vendor/','/worktrees/','/node_modules/','/raw/')):continue
    for term in set(re.findall(r'\b[a-zA-Z][a-zA-Z0-9_]{8,}\b',txt,re.ASCII)) & targets:
        seen[term].add(match[1])
hits={i:{t:sorted(seen[t]) for t in terms if seen[t]} for i,terms in markers.items()}
hits={i:v for i,v in hits.items() if v}
print(len(active),len(targets),len(hits),Counter(rows[i]['project']for i in hits))
for i,v in [(i,v)for i,v in hits.items() if rows[i]['project']=='Без привязки'][:10]:print(str(v)[:130])
Path(__file__).with_name('symbol-matches.json').write_text(json.dumps(hits,sort_keys=True),'utf8')
