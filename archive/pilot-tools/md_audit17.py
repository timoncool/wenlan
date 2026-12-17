import sys;sys.stdout.reconfigure(encoding="utf-8")
import pathlib,json,hashlib,collections,re,os
P=pathlib.Path
b=P('F:/AI/Wenlan');stage=b/'wiki-stage';u=P.home()
docs=json.loads((stage/'corpus-v2/inventory.json').read_bytes())['docs']
by=collections.defaultdict(list)
for v in docs:
 m=re.search('-([a-f0-9]{12})-\\d+\\.md$',v['path'])
 if m:by[m[1]].append(v['path'])
data=json.loads((b/'expanded/metadata/local-files.json').read_bytes())
paths={v['path'].lower():v for v in data}
facts=collections.defaultdict(set)
for r in map(json.loads,(stage/'digest-v4/ledger-17a.jsonl').read_bytes().splitlines()):
 if 'claim'in r:facts[r['claim']['source']].add(r['id'])
live=set()
for f in (stage/'pages-17e/published').glob('*.json'):live.update(json.loads(f.read_bytes())['claims'])
roots=[('cluster',P('superpowers/cluster')),('project',P('music-studios')),('memory',u/'.claude/projects/D--Projects-TEMP/memory')]
for d in P('superpowers').iterdir():
 if d.is_dir() and re.search('studio|yue2|videosos|pixoo|bulka|dungeon|ace-step',d.name,re.I):roots.append(('superpowers',d))
for d in (u/'.claude/skills').iterdir():
 if d.is_dir() and re.search('studio|yue2|videosos|pixoo|bulka|dungeon|ace-step|ui-design-gate',d.name,re.I):roots.append(('skills',d))
roots.append(('shared',P('D:/Projects/claude-skills')))
out=[]
for group,d in roots:
 for root,dirs,files in os.walk(d):
  dirs[:]=[f for f in dirs if f not in {'.git','target','node_modules','vendor','thirdparty','third_party','dist','build','.venv','.wrangler','_refs','worktrees','.worktrees'} and not ((P(root)/f).lstat().st_file_attributes & 1024)]
  for fn in files:
   if not fn.lower().endswith('.md'):continue
   p=(P(root)/fn).absolute()
   if group=='shared' and not re.search('studio|audiocpp|yue2|ace.step|speech|dub-|release|cluster|codex-system|pixoo|videosos|bulka',str(p),re.I):continue
   if group=='memory' and not re.search(r'studio|yue2|videosos|pixoo|bulka|dungeon|ace.step|cluster|minimax|speech|music|audio|dub_|codex.system',fn+' '+p.read_text('utf8',errors='replace'),re.I):continue
   try:sha=hashlib.sha256(p.read_bytes()).hexdigest()
   except OSError:continue
   old=paths.get(str(p).lower(),{})
   docs2=by[sha[:12]]
   ids=set().union(*(facts[x] for x in docs2))
   out.append(dict(group=group,path=str(p),known=bool(old),changed=bool(old and old['sha']!=sha),copies=docs2,claims=len(ids),live=len(ids&live)))
for g in sorted(set(r['group']for r in out)):
 a=[x for x in out if x['group']==g]
 print(g,len(a),sum(bool(x['copies'])for x in a),sum(bool(x['claims'])for x in a),sum(bool(x['live'])for x in a),sum(x['changed']for x in a))
 print('missing', [P(x['path']).name for x in a if not x['copies']][:4])
for x in out:
 if x['path'].endswith(('studio-iteration.md','CODEX-SYSTEM.md','studio-cluster\\SKILL.md','cluster\\LESSONS.md','cluster\\BOARD.md')):print(x)
P('kb-audit-1216/md-audit17.json').write_text(json.dumps(out,ensure_ascii=False),'utf8')
