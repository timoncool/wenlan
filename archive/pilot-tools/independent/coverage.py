from pathlib import Path
import json,collections
import sys,re
sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
from expand_local import sanitize
src=Path("F:/AI/Wenlan/expanded/metadata/codex-selected.json")
rows=json.loads(src.read_bytes())
paths={p.stem[-36:]:p for p in (Path.home()/'.codex/sessions').rglob('rollout-*.jsonl')}
count=collections.Counter()
for r in rows:
 p=paths.get(r['id'])
 if not p:count['no_rollout']+=1;continue
 count['files']+=1
 a,b=collections.Counter(),collections.Counter()
 for line in p.open('rb'):
  if not any(t in line for t in [b'item_completed',b'"message"',b'"user_message"',b'"agent_message"']): continue
  try:v=json.loads(line); x=v['payload']
  except Exception:count['malformed']+=1;continue
  if v['type']=='event_msg' and x.get('type')=='item_completed':
   y=x.get('item',{}); role={'UserMessage':'user','AgentMessage':'assistant'}.get(y.get('type'))
   if not role:continue
   for t in y.get('content',[]):
    if t.get('text','').strip():a[role,t['text'].strip()]+=1;count[role+'_'+str(t.get('type'))]+=1
  if v['type']=='response_item' and x.get('type')=='message' and x.get('role') in ('user','assistant'):
   for t in x.get('content',[]):
    if t.get('text','').strip():b[x['role'],t['text'].strip()]+=1
 docs=[src.parents[1]/'documents'/f for f in r['files']]
 count['missing_docs']+=sum(not f.exists() for f in docs)
 output='\n'.join(f.read_text(encoding='utf-8') for f in docs if f.exists())
 for (role,t),num in (a-b).items():
  if not any(t in val for rr,val in b if role==rr):
   count[role+'_not_substring']+=num
   if t not in output:
    count[role+'_also_not_in_export']+=num
    v=sanitize(t.split('## My request:')[-1])
    if not v:count['empty_after_cleanup']+=num
    elif v in output:count['found_cleaned']+=num
    elif re.sub(r'\s+','',v) in re.sub(r'\s+','',''.join(f.read_text(encoding='utf-8').split('\n\n',1)[-1] for f in docs)):count['split']+=num
    else:count['unresolved']+=num
 for role in ['user','assistant']:
  n=sum(v for k,v in (a-b).items() if k[0]==role)
  count[role+'_unmatched']+=n;count[role+'_files_unmatched']+=int(n>0)
 count['nested_files']+=int(bool(a));count['response_files']+=int(bool(b))
print(dict(count))
