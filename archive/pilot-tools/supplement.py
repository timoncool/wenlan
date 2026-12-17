from studios_import import *
root=T/'music-studios'
seen={h for p,h,f in js.loads((M/'work.json').read_bytes())}
out=[]
def put(p,label,kind):
 if not p.is_file() or p.stat().st_size>1500000:return
 data=p.read_bytes();h=digest(data)
 if h in seen or b'\0' in data:return
 seen.add(h)
 text=clean(data.decode('utf8',errors='replace'))
 if text:out.append([str(p),label,h,save('extra',kind+'-'+h[:16],'# '+kind+' | '+label,text)])
for d in root.iterdir():
 if d.name.startswith(('_','.')):continue
 for p in (d/'.claude/skills').glob('**/*.md'):put(p,str(p),'Skill')
for d in [T/'claude-memory',H/'.codex/memory/claude-import/memory']:
 for p in d.glob('*.md'):
  if tags(p.name+' '+p.read_text('utf8',errors='ignore')):put(p,p.name,'Claude-memory')
versions={}
for line in open(M/'history.jsonl','rb'):
 x=js.loads(line);d=C/'file-history'/x['sid']
 if x['child'] or not x['files'] or not d.is_dir():continue
 for l in open(x['path'],'rb'):
  if b'"type":"file-history-snapshot"' not in l[:120]:continue
  try:snap=js.loads(l)['snapshot']['trackedFileBackups']
  except Exception:continue
  for path,backup in snap.items():
   name=backup.get('backupFileName')
   if not name or not re.fullmatch(r'[a-f0-9]+@v\d+',name) or not tags(path):continue
   p=P(path)
   if p.suffix.lower() not in '.rs .cpp .ts .js .md .toml .tsx .py .cs .hpp .h .vue .svelte .css .cu .c .txt .ps1'.split() or re.search(r'(?i)password|secret|credential|\.env|token\.|auth\.|node_modules|third.party|vendor|\.min\.',path):continue
   if not p.is_absolute():p=T/p
   if not p.is_relative_to(T) or p.is_file() or not (d/name).is_file():continue
   stamp=backup.get('backupTime','')
   if path not in versions or stamp>versions[path][0]:versions[path]=(stamp,d/name)
for path,(stamp,p) in versions.items():put(p,stamp+' '+path,'Claude-history-backup')
(M/'extra.json').write_bytes(js.dumps(out))
print(collections.Counter(f[0][0].split(chr(92))[-1].split('-')[0] for p,label,h,f in out),sum(len(f) for p,label,h,f in out))
