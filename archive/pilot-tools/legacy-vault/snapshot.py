from studios import *
a=j.loads((B/'projects.json').read_bytes())
paths=collections.defaultdict(list)
for line in (B/'symbols.ndjson').open('rb'):
 k,ref,f,sha,n,ids=j.loads(line)
 paths[k].append((f,sha,n))
report=[];aliases=collections.defaultdict(list)
for i,info in enumerate(a):
 k=info['id'];p=P(info['path']);base=V/'codebase'/k
 C['projects'][k]['roots']=['materials/'+k,'codebase/'+k]
 proc=sp.Popen(['git','-C',p,'cat-file','--batch'],stdin=sp.PIPE,stdout=sp.PIPE)
 selected=0
 for f,sha,n in paths[k]:
  if not re.search(r'\.(?:ts|tsx|rs|cpp|cc|c|h|hpp|js|mjs|py|svelte|vue|go|sh|ps1)$',f):continue
  if not f or '..' in P(f).parts or P(f).is_absolute():raise ValueError(f)
  if re.search(r'(?i)(?:^|/)(?:tests?|__tests__|testdata|demo|bench|benchmarks|examples|sample|dist|docs|tools|experiments|packages/[^/]+/test|scripts/test)/|(?:\.test|\.spec|\.generated)\.|(?:^|/)tests?\.rs$',f):continue
  if k=='ace-step-studio' and f.startswith('ACE-Step-1.5/'):continue
  if k=='game-dub' and f.startswith('dub-studio/'):continue
  if k in ['hot-step-cpp','sceneworks-inference','audio-cpp','stable-diffusion-cpp','transcribe-cpp'] and not re.search(r'(?i)(?:^|/)(?:api|lib|main|mod|server|cli|engine|adapter|inference|backend|pipeline|whisper|transcribe|tts|audio|vocal|asr|stable-diffusion|c_api|ffi|runtime|app|model|loader|models|synth|vocoder|tokenizer|train|training|midi|generate|routes|index|router|bridge|translate|vulkan|cuda|sampler|infer|separation)\.\w+$',f):continue
  aliases[sha].append(k+'/'+f)
  if not n or n>2_000_000:continue
  proc.stdin.write((sha+'\n').encode());proc.stdin.flush()
  hdr=proc.stdout.readline().split();b=proc.stdout.read(int(hdr[2]));proc.stdout.read(1)
  if len(b)!=n:raise ValueError(f)
  if b'\0' in b:continue
  dest=base/f;dest.parent.mkdir(parents=True,exist_ok=True)
  if not dest.exists() or dest.read_bytes()!=b:dest.write_bytes(b)
  selected+=1
 proc.stdin.close();proc.wait()
 report.append([k,len(paths[k]),selected])
 print(report[-1],flush=True)
write(B/'code-scope.json',j.dumps(report).decode())
write(B/'shared-files.json',j.dumps({k:v for k,v in aliases.items() if len(v)>1}).decode())
write(cfg,j.dumps(C,option=j.OPT_INDENT_2).decode())
print('files',sum(x[2] for x in report),'unique',len(aliases))
