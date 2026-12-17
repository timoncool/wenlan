import json,hashlib,sqlite3,subprocess
from pathlib import Path as P
b=P('F:/AI/Wenlan');m=b/'expanded/metadata'
ledger=json.loads((m/'ledger-v3.json').read_bytes())
work={P(f):(h,docs) for f,h,docs in json.loads((b/'audit/work.json').read_bytes())}
def git(p,*args):return subprocess.check_output(['git','--no-optional-locks','-C',str(p),*args]).decode('utf8').strip()
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
target=git('music-studios/yue2-5','rev-parse','HEAD')
rows={P(t[0]):t[3] for t in ledger if t[1]=='inventory-only' and 'worktrees' in t[0]}
db=sqlite3.connect((b/'studios-giga/memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
registered={P(p):h for p,h in db.execute("select file_path,content_hash from source_sync_state where source_id='obsidian-studios'")}
result={'target':target,'trees':{},'errors':[]}
for tree in sorted(set(P(*p.parts[:p.parts.index('worktrees')+2]) for p in rows)):
 rev=git(tree,'rev-parse','HEAD')
 files=[p for p in rows if p.is_relative_to(tree)]
 changed=[tree/p for p in git(tree,'diff','HEAD','--name-only').splitlines()]
 verified=[]
 for f in files:
  if not f.is_file() or sha(f)!=rows[f] or f in changed:result['errors'].append(str(f))
 for f in changed:
  if f not in work or not f.is_file() or work[f][0]!=sha(f):result['errors'].append(str(f));continue
  for rel,_,h in work[f][1]:
   p=b/'studios'/rel
   if registered.get(p)!=h or sha(p)!=h:result['errors'].append(str(p))
   else:verified.append(rel)
 x=git(tree,'log','--right-only','--cherry-pick','--no-merges','--format=%H %cs %s',target+'...'+rev).splitlines()
 data={'revision':rev,'inventory':len(files),'modified':len(changed),'verified_docs':verified,'unmatched_commits':x}
 result['trees'][tree.name]=data
 print(tree.name,len(files),len(changed),len(verified),len(x),x[:1])
print('errors',len(result['errors']),result['errors'][:2])
P('kb-audit-1216/history-coverage.json').write_text(json.dumps(result,ensure_ascii=False,indent=2),'utf8')
