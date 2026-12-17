from expand_local import *
import zipfile,io
old={}
for name in ['work','extra']:
 for item in j.loads((b.parent/'audit'/(name+'.json')).read_bytes()):
  if isinstance(item,list) and len(item)>=3:old[item[1]]=item[0]
docs={};files=[];rejected=Counter()
skip={'.git','node_modules','target','dist','build','vendor','third_party','__pycache__','.venv','venv','.cache','cache','.next','.nuxt','out','coverage','bin','site-packages','deps','_deps','cmakefiles','cmake-build-release','.idea','cache_data'}
def add(p,raw,cat,topic,origin):
 if len(raw)>8_000_000 or b'\0' in raw:rejected['binary_or_large']+=1;return
 try:txt=raw.decode('utf-8-sig')
 except UnicodeError:rejected['encoding']+=1;return
 label=tags(str(p)) or topic or tags(txt[:150000])
 if not label:return
 name=P(str(p)).name;finger=hashlib.sha256(raw).hexdigest()
 r=dict(path=str(p),topics=label,sha=finger,origin=origin)
 if finger in old:r['existing']=old[finger]
 elif finger in docs:r['duplicate']=docs[finger]
 else:
  f=re.sub(r'[^\w.-]','_',name)[:78]+'-'+finger[:12]
  out=write(cat,f,', '.join(label)+' | '+name,str(p)+'\n\n'+txt)
  if not out:return
  docs[finger]=out[0];r['files']=out
 files.append(r)
def crawl(d,cat,mode='tag'):
 if not d.is_dir():return
 for parent,dirs,names in os.walk(d):
  dirs[:]=[n for n in dirs if n.lower() not in skip and not (P(parent)/n).is_symlink() and not re.search('(?i)(?:^|[-_])(?:node_modules|secrets|credentials|agent-supervisor|codex-supervisor)(?:$|[-_])',n)]
  for name in names:
   p=P(parent)/name
   if re.search(r'(?i)(?:token[s]?\.json|creds|cookies|password|secrets|auth\.json|\.env|\.min\.[a-z]+|lock\.json|lock\.yaml|\.key$|\.pem$)',name) or p.is_symlink():continue
   ext=p.suffix.lower()
   if ext not in ('.md','.mdx','.txt','.rst','.adoc','.org','.markdown','.patch','.diff','.json','.yaml','.yml','.toml','.rs','.py','.ts','.js','.cpp','.h','.vue','.tsx','.ps1','.sh','.css','.html'):continue
   if mode=='notes' and ext not in ('.md','.mdx','.txt','.rst','.adoc','.org','.markdown','.diff','.patch'):continue
   rel=str(p.relative_to(d));topic=tags(rel)
   if mode=='studios' and not topic:
    if rel.split(os.sep)[0] not in ['cluster','ace-studio','dubstudio-longform','drama3','gta5-ai-npc','gta-v-dubbing','game-dub','studio-hub']:continue
    topic=['Studios']
   if mode=='skills' and not topic and not re.search(r'(?i)studio-cluster|yue2|music3|studio-iteration',rel):continue
   if mode=='tag' and not topic and ext not in ['.md','.mdx','.txt','.rst','.org','.markdown']:continue
   if mode=='repos' and not topic:topic=['Studios']
   if ext in ['.html','.js','.css','.json'] and mode not in ('skills','repos') and not re.search('(?i)notes|plan|spec|brief|issue|release|changelog|memory|review|handoff|report|ticket',name):continue
   try:
    if p.stat().st_size>8_000_000:rejected['large']+=1;continue
    add(p,p.read_bytes(),'changelogs' if re.search('(?i)change[-_ ]?log|release[-_ ]?note|whats[-_ ]?new|^changes[.]',name) else cat,topic,str(d))
   except OSError:rejected['io']+=1
 print(cat,d,len(files),len(docs),flush=True)
def pixoo():
 repo='timoncool/pixoo-studio'
 sha=subprocess.check_output(['gh','api','repos/'+repo+'/commits/main','--jq','.sha']).decode().strip()
 z=zipfile.ZipFile(io.BytesIO(subprocess.check_output(['gh','api',f'repos/{repo}/zipball/{sha}'])))
 for x in z.infolist():
  fn=x.filename.partition('/')[2]
  if x.is_dir() or set(P(fn).parts)&skip or x.file_size>4e6 or re.search(r'(?i)lock|\.env|credential|secret|\.key',fn) or P(fn).suffix.lower() not in '.rs .md .ts .vue .js .py .toml .txt .html .css .yml .json'.split():continue
  add('https://github.com/'+repo+'/blob/'+sha+'/'+fn,z.read(x),'pixoo',['Pixoo'],sha)
 print('pixoo',sha,flush=True)
if __name__=='__main__':
 for p in (home/'.claude/projects').glob('*/memory'):crawl(p,'memory')
 for p in (temp/'memory',temp/'claude-memory',temp/'docs',home/'.claude/agent-memory',home/'.claude/plans',home/'.claude/commands',home/'.claude/rules',home/'.codex/memories',temp/'.claude',temp/'.codex'):crawl(p,'memory')
 for p in (home/'.claude/skills',home/'.agents/skills',home/'.codex/skills',temp.parent/'claude-skills'):crawl(p,'skills','skills')
 crawl(temp/'superpowers','superpowers','studios')
 for sub in 'art-studio speech-studio dub-studio YuE2-Studio ACE-Step-cpp-Studio MiniMax-Music3-Studio studio-hub dungeon-ultimate videosos bulka game-dub audio.cpp studio-hub-client music-studio-core yue2-5'.split():crawl(temp/'music-studios'/sub,'projects','repos')
 for sub in temp.iterdir():
  if sub.is_dir() and tags(sub.name) and not sub.name.startswith(('music-studios','kb-audit')):crawl(sub,'project-notes','notes')
 try:pixoo()
 except Exception as e:print('pixoo error',str(e)[:150],flush=True)
 (meta/'local-files.json').write_bytes(j.dumps(files));print('TOTAL',len(files),len(docs),rejected,flush=True)
