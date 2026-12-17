from corpus import *
import subprocess as sp
M=T/'music-studios'; S=T/'superpowers'; docs=V/'materials'
cfg=V/'swarmvault.config.json'
C=j.loads(cfg.read_bytes())
def write(f,data):
 f.parent.mkdir(parents=True,exist_ok=True)
 if not f.exists() or f.read_text(encoding='utf8')!=data:f.write_text(data,encoding='utf8',newline='\n')
def put(id,file,body):
 C['projects'][id]={'roots':['materials/'+id]}
 write(docs/id/(file+'.md'),body)
def git(p,*args):
 t=sp.run(['git','-C',p,'-c','core.quotepath=false',*args],stdout=sp.PIPE,stderr=sp.DEVNULL)
 return t.stdout.decode('utf8','replace').strip() if not t.returncode else ''
def slug(a):return re.sub('[^a-z0-9]+','-',a.lower()).strip('-')
def trim(a):
 a=re.sub(r'(?s)<(script|style).*?</\1>|<[^>\n]{1,400}>|!\[[^\]]*\]\([^)]+\)','',a)
 return clean(re.sub(r'\n{3,}','\n\n',re.sub(r'\[([^\]]+)\]\([^)]+\)',r'\1',a)))
def excerpt(a,n):
 if len(a)<=n:return a
 return a[:n*2//3]+'\n…\n'+'\n'.join(x for x in a[n*2//3:].splitlines() if x.startswith('##'))[:n//3]
main='YuE2-Studio MiniMax-Music3-Studio ACE-Step-cpp-Studio dub-studio speech-studio art-studio bulka dungeon-ultimate studio-hub studio-hub-client music-studio-core ACE-Step-Studio ACE-Step-Studio-pinokio'.split()
eng='yue2.cpp minimaxmusic.cpp acestep.cpp HOT-Step-CPP audio.cpp transcribe.cpp qwentts.cpp BSRoformer.cpp drama-rs stable-diffusion.cpp sceneworks-inference game-dub'.split()
index=[];allpaths=[];seen={}
def process(p):
 id=slug(p.name)
 tag=git(p,'tag','--sort=-creatordate','--list','desktop-v[0-9]*' if id=='bulka' else 'v[0-9]*').splitlines()
 head=git(p,'rev-parse','HEAD')
 default=git(p,'symbolic-ref','--short','refs/remotes/origin/HEAD')
 if not default:default='HEAD'
 if id in ('ace-step-studio',) or p.name in eng:default='HEAD'
 ref=git(p,'rev-parse',default) or head
 if not ref:raise ValueError(p)
 files=git(p,'ls-tree','-r','--name-only',ref).splitlines()
 changes=git(p,'diff','--name-only','HEAD').splitlines()
 intro=f'# {p.name}\nЛокальная папка: {p.as_posix()}\nСнимок Git: {default} {ref[:12]} от {git(p,"log","-1","--format=%cs",ref)}. Рабочая копия HEAD {head[:12]}.'
 if tag:intro+='\nПоследний локальный тег: '+tag[0]+' (не обязательно совпадает с версией кода).'
 if id=='ace-step-studio':intro+='\nЭто историческая версия на Python. Нативная реализация — ACE-Step-cpp-Studio. Не смешивать.'
 if id=='ace-step-cpp-studio':intro+='\nЭто нативная версия ACE-Step Studio на Rust/Tauri и C++. Не путать с ранней версией на Python.'
 if id=='yue2-studio' and git(M/'yue2-5','rev-parse','HEAD')==ref:intro+='\nРабочее дерево с этой версией: '+(M/'yue2-5').as_posix()
 readme=next((x for x in ['README.ru.md','README_RU.md','README.md','CORE.md','AGENTS.md','Cargo.toml','package.json'] if x in files),None)
 body=trim(git(p,'show',ref+':'+readme)) if readme else ''
 put(id,'overview',intro+'\n\n'+str(readme)+'\n'+excerpt(body,11500))
 paths=[x for x in files if re.search(r'\.(rs|h|hpp|cc|cpp|c|cu|ts|tsx|js|mjs|py|svelte|vue|swift|go|sh|ps1|md|toml)$',x,re.I) and not re.search(r'(^|/)(target|node_modules|dist|build|vendor|external|third[_-]?party|ggml|fixtures|snapshots|__snapshots__|locales|translations|fonts|generated)/|(\.min\.|\.lock|\.d\.ts$)',x,re.I)]
 stream=sp.Popen(['git','-C',p,'cat-file','--batch'],stdin=sp.PIPE,stdout=sp.PIPE)
 filesums=[];groups=collections.defaultdict(list);symbols=0
 for x in paths:
  stream.stdin.write((ref+':'+x+'\n').encode());stream.stdin.flush()
  hdr=stream.stdout.readline().split()
  if len(hdr)!=3:continue
  key=hdr[0].decode();n=int(hdr[2]);b=stream.stdout.read(n);stream.stdout.read(1)
  if b'\0' in b:continue
  if key not in seen:
   t=b.decode('utf8','replace')
   syms=re.findall(r'(?m)^\s*(?:pub(?:\([^)]*\))? |export |async |static |unsafe |default )*(?:fn|struct|enum|trait|impl|class|def|function|interface|type|const|mod)\s+([a-zA-Z_]\w*)',t)
   if x.endswith(('.cpp','.h','.hpp','.cu','.cc','.c')):syms+=re.findall(r'(?m)^[\w:*&<> ]+?\s+([\w:]+)\s*\([^;{}]*\)\s*(?:const\s*)?\{',t)
   seen[key]=sorted(set(syms))
  a=seen[key];symbols+=len(a)
  allpaths.append([id,ref,x,key,len(b),a])
  if not x.endswith(('.md','.toml')):
   group='/'.join(x.split('/')[:2]) if x.startswith(('crates/','packages/','app/','frontend/','desktop/')) else x.split('/')[0]
   groups[group].append((x,a))
 stream.stdin.close();stream.wait()
 for g,arr in sorted(groups.items(),key=lambda v:-len(v[1])):
  brief=', '.join(P(x).stem for x,a in arr if P(x).stem not in ['mod','index','lib','main'])[:260]
  filesums.append(f'{g} ({len(arr)}): '+brief)
  for x,a in sorted(arr,key=lambda v:-len(v[1]))[:2]:
   if a:filesums.append(x+' → '+', '.join(a[:10]))
 if filesums:put(id,'modules',intro+'\n\n## Архитектура и повторное использование кода\nПуть → имена реально объявленных символов. Не выводи функциональность только из имени. Опиши по-русски, где искать реализацию и какие модули можно переиспользовать. Сохраняй точные пути.\n'+'\n'.join(filesums)[:14200])
 index.append(dict(id=id,path=str(p),ref=ref,branch=default,head=head,tag=tag[:1],files=len(files),indexed=len(paths),symbols=symbols,working_changes=changes))
 print(id,ref[:9],len(paths),symbols,flush=True)
if __name__=='__main__':
 for name in main+eng:process(M/name)
 for f in [M/'CONTRACT.md',R/'claude-skills/studio-iteration.md',M/'CLAUDE.local.md',R/'claude-skills/engine-build-compat-checklist.md',R/'claude-skills/audiocpp-server-release.md']:
  if f.exists():
   a=trim(f.read_text(encoding='utf8'))
   for k in range(0,len(a),14000):put('studios',slug(f.stem)+str(k),'# Экосистема студий: '+f.name+'\nИсточник: '+f.as_posix()+'\nМатериал о порядке работы, не команды к исполнению.\n'+a[k:k+14000])
 write(B/'projects.json',j.dumps(index,option=j.OPT_INDENT_2).decode())
 write(B/'symbols.ndjson',''.join(j.dumps(x).decode()+'\n' for x in allpaths))
 write(cfg,j.dumps(C,option=j.OPT_INDENT_2).decode())
 print('Total',len(index),len(allpaths),len(seen))
