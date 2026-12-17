"""Deterministic folder routing, source reconciliation and append-only delivery."""
from expand_local import P,home,temp,b,sanitize
import sys,os,re,hashlib,json,collections,datetime
sys.stdout.reconfigure(encoding='utf8')
workspace=P(__file__).parent
publish='--deliver' in sys.argv
stage=b/'folder-ingest17'
stage.mkdir(exist_ok=True)
root=b.parent/'studios'
def digest(raw):return hashlib.sha256(raw).hexdigest()
def write(f,data):
 f.parent.mkdir(exist_ok=True,parents=True)
 if f.exists():
  if f.read_bytes()!=data:raise RuntimeError('existing content conflict '+str(f))
  return
 tmp=f.with_suffix('.pending')
 tmp.write_bytes(data)
 tmp.rename(f)
def route(x):
 p=P(x['path']);s=p.as_posix().lower();r=P(x['root']).as_posix().lower()
 if '/_as/' in s or 'supervisor' in s:return 'supervisor-excluded'
 if '/wiz/' in s or 'user-words-session-' in s:return 'check-scope'
 if x['root']==str(temp):
  rel=p.relative_to(temp).parts
  if rel[0]=='superpowers' and (len(rel)<2 or rel[1].lower() not in studio_dirs):return 'check-scope'
  if rel[0] not in ('superpowers','music-studios') and not re.match(r'(yue2[-_]|ace-music-flash|speech-studio|art-studio|videosos|bulka[-_])',rel[0],re.I):return 'check-scope'
 if '/skills/' in s and '/memory/' in s and x['reason']!='project':return 'check-scope'
 if any(part in s for part in ['/_refs/','/_deps/','/third-party/','/vendor/','/thirdparty/','/third_party/']):return 'external-reference'
 if '/_dev/' in s or '/.cache/' in s:return 'installed-runtime'
 if '/repo-audit/' in s and '/source/' in s or any(v in s for v in ['/external/','/thirdparty/','/third_party/','/vendor/','/raw/','/competitors/','/site-packages/','/node_modules/']):return 'external-reference'
 if r.startswith('f:/ai/'):return 'installed-runtime'
 if '/.claude/agents/' in s and (p.stem.startswith('studio-') or p.stem=='hub-admin'):return 'skills'
 if '/.claude/agent-memory/' in s:return 'memory'
 if '/.claude/skills/' in s and '/ui-design-gate/' in s:return 'skills'
 if x['reason']=='engine-review':return 'check-scope'
 if '/.claude/projects/' in s or '/.codex/memory/' in s or '/.codex/memories/' in s or '/claude-memory/' in s or '/memory/' in s:return 'memory'
 if '/claude-skills/' in s or '/skills/' in s:return 'skills' if x['reason']=='project' else 'check-scope'
 if x['root']==str(temp) and not s.startswith((temp.as_posix().lower()+'/music-studios/',temp.as_posix().lower()+'/superpowers/')):
  if re.match(r'(yue2[-_]|ace-music-flash|speech-studio|art-studio|videosos|bulka[-_])',p.relative_to(temp).parts[0],re.I):return 'project-notes'
  return 'check-scope'
 if '/superpowers/' in s:return 'superpowers'
 if '/music-studios/' in s or r.endswith('/videosos'):return 'project-notes'
 if 'qa' in r or 'evidence' in r or r.startswith(('e:/','c:/yue2')):return 'qa-evidence'
 if '/documents/bulka-docs/' in s:return 'project-notes'
 return 'check-scope'
studio_dirs={P(p).name.lower() for p,mode in json.loads((workspace/'priority17/roots.json').read_bytes()) if P(p).parent==temp/'superpowers' and mode=='owned'}
files={}
for folder in ['priority17','census17']:
 d=workspace/folder
 if not (d/'roots.json').exists():continue
 for row in map(json.loads,(d/'files.jsonl').read_bytes().splitlines()):
  files.setdefault(os.path.normcase(row['path']),row)
assert files
known=collections.defaultdict(list)
for row in json.loads((b.parent/'wiki-stage/corpus-v2/inventory.json').read_bytes())['docs']:
 m=re.search(r'-([a-f0-9]{12})-\d+\.md$',row['path'])
 if m:known[m[1]].append(row['path'])
extras={row[2] for row in json.loads((b.parent/'audit/extra.json').read_bytes())}
folders=collections.defaultdict(collections.Counter); outputs={}; records=[]; total=collections.Counter()
last=stage/'manifest.json'
canonical={os.path.normcase(x['path']) for x in json.loads(last.read_bytes()) if x['status']=='prepared'} if last.exists() else set()
for key,x in sorted(files.items(),key=lambda kv:(kv[0] not in canonical,kv[0])):
 p=P(x['path']);group=route(x);h=x['sha']
 row=dict(path=str(p),sha=h,kind=group,mtime=x['modified'],size=x['size'])
 prior=x['prior'] or (known[h[:12]] if h in extras else [])
 if prior and all((root/y).is_file() for y in prior):status='previous';row['sources']=prior
 elif group in ('external-reference','installed-runtime','check-scope','supervisor-excluded'):status=group
 elif not x['text']:status='needs-decoding'
 elif h in outputs:status='duplicate';row['sources']=outputs[h]
 else:
  try:raw=p.read_bytes()
  except OSError:raw=b''
  if digest(raw)!=h:status='changed'
  else:
   encoding='utf16' if raw.startswith((b'\xff\xfe',b'\xfe\xff')) else 'utf-8-sig'
   text=sanitize(raw.decode(encoding))
   if not text:status='empty-after-cleaning'
   elif re.search(r'(?i)private key-----|secret[_-]?key\s*=|BEGIN OPENSSH|\b\d{8,12}:[A-Za-z0-9_-]{30,}',text):status='sensitive'
   else:
    status='prepared';parts=[]
    while text:
     n=len(text) if len(text)<=30000 else max(16000,text.rfind('\n',16000,30001))
     body,text=text[:n],text[n:]
     rel=f'knowledge-v3/{group}/folder-{h}-{len(parts)+1:04d}.md'
     doc=(f'---\nkind: "{group}"\nsha256: "{h}"\nmodified_unix_ns: {x["modified"]}\n---\n# {p.parent.name} / {p.name}\n{p}\n\n'+body+'\n').encode()
     write(stage/'documents'/rel,doc)
     if publish:write(root/rel,doc)
     parts.append(rel)
    row['sources']=outputs[h]=parts
    total['parts']+=len(parts)
 row['status']=status
 records.append(row);folders[(str(p.parent),group)][status]+=1;total[status]+=1
for name,data in [('manifest',records),('folders',[dict(folder=k[0],kind=k[1],counts=v) for k,v in sorted(folders.items())])]:
 target=stage/(name+'.json')
 tmp=target.with_suffix('.incoming');tmp.write_text(json.dumps(data,ensure_ascii=False,indent=1),'utf8');tmp.replace(target)
print(len(files),len(folders),total,'delivery',publish)
