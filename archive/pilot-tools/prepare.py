from studios_import import *
a=list(map(js.loads,open(M/'history.jsonl','rb')))
for x in a:
 if not x['files'] or x['child']:continue
 names=[P(f[0]).stem for f in x['files']]
 t=(S/x['files'][0][0]).read_text('utf8')
 q=re.findall(r'^## [^ ]+ Илья\n([^\n]+)',t,re.M)
 sample=next((v for v in q if len(v)>18 and tags(v)),next(iter(q),''))[:300]
 save('00-sessions',x['sid']+'-index',t.splitlines()[0],f"{t.splitlines()[2][3:13]} | {x['messages']} блоков диалога\n"+sample+'\n'+' '.join('[['+n+']]' for n in names))
if 'work' not in sys.argv:sys.exit()
root=T/'music-studios'
paths=set(root.glob('*/README*.md'))|{root/'speech-studio/crates/speech-text/src/stress.rs'}
for d in root.iterdir():
 if d.is_dir() and not d.name.startswith(('_','.')):paths.update(d.glob('CLAUDE*.md'))
for x in a:
 if not x['files']:continue
 for raw in x['paths']:
  p=P(raw)
  if not p.is_absolute() or not p.is_relative_to(T) or p.suffix.lower() not in '.md .rs .cpp .js .ts .py .h .hpp .tsx .jsx .vue .svelte .cs .css .toml .c .cu .ps1 .html .txt .sh .swift'.split():continue
  r=p.relative_to(T)
  if r.parts[0].lower() in ('superpowers','music-studios'):r=P(*r.parts[1:])
  if not r.parts or r.parts[0].startswith(('_','.')) or not (root/r.parts[0]).is_dir():continue
  paths.add(p if p.is_file() else root/r)
for d,glob in [(C/'projects','*/memory/**/*.md'),(C/'agent-memory','**/*.md'),(C/'skills','**/*.md'),(C/'plans','*.md'),(P('D:/Projects/claude-skills'),'*.md')]:
 for p in d.glob(glob):
  if p.is_file() and p.stat().st_size<2000000 and tags(str(p)+' '+p.read_text('utf8',errors='ignore')):paths.add(p)
seen=set();out=[]
for p in sorted(paths):
 if re.search(r'(?i)(?:[\\/](?:\.git|target|build|dist|third.party|vendor|node_modules|trash|external|_ab|_refs|generated|\.venv|deps)[\\/]|\.min\.|secret|credential|password|\.env\b|token\.|auth\.|[\\/]_.*backup)',str(p)):continue
 if not p.is_file() or p.stat().st_size>3000000 or p.name=='CONTRACT.md' and p.parent==root:continue
 if not any(p.resolve().is_relative_to(d) for d in (T,C,P('D:/Projects/claude-skills'))):continue
 data=p.read_bytes();h=digest(data)
 if h in seen or b'\0' in data:continue
 seen.add(h);body=clean(data.decode('utf8',errors='replace'))
 if not body:continue
 out.append([str(p),h,save('work',p.name[:60]+'-'+h[:12],'# '+p.parent.name+' / '+p.name+'\n'+str(p),body)])
(M/'work.json').write_bytes(js.dumps(out));print(len(out),sum(len(x[2]) for x in out))
