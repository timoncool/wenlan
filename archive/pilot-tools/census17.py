"""Read-only source census. Never use the imported folders as the search roots."""
from pathlib import Path as P
import os,re,hashlib,json,collections,sys,time
sys.stdout.reconfigure(encoding='utf8')
base=P('F:/AI/Wenlan')
focus='--priority' in sys.argv
out=P(__file__).parent/('priority17' if focus else 'census17');out.mkdir(exist_ok=True)
u=P.home(); t=P.cwd()
sha=lambda v:hashlib.sha256(v).hexdigest()
by=collections.defaultdict(list)
for row in json.loads((base/'wiki-stage/corpus-v2/inventory.json').read_bytes())['docs']:
 match=re.search(r'-([0-9a-f]{12})-\d+\.md$',row['path'])
 if match:by[match[1]].append(row['path'])
prev={}
for name in ['work','extra']:
 for p,h,*rest in json.loads((base/'audit'/(name+'.json')).read_bytes()):prev[h if name=='work' else rest[0]]=p
for v in json.loads((base/'expanded/metadata/local-files.json').read_bytes()):prev[v['sha']]=v['path']
contract=(base/'studios/projects/studio-contract.md').read_text('utf8').strip()
def rx(s):return re.compile(s,re.I)
specific=rx(r'music[-_ ]?studios?|(?:art|speech|dub|ace|yue2|minimax|pixoo|dots[-_ ]?tts|higgsaudio)[-_ ]?studio|studio[-_ ]?(?:iteration|cluster|hub|art|ace|dub|minimax|speech|yue2|bulka|dungeon)|\byue[- ._]?2|mini[-_ ]?max[-_ ]?music|ace[-_ ]?step|video[-_ ]?sos|pixoo|булка|bulka|dungeon[-_ ]?ultimate|game[-_ ]?dub|drama-rs|audio\.cpp|transcribe\.cpp|qwentts\.cpp|music-studio-core|speech-text|art-engine-sdcpp|(?:арт|спич|даб|музыкальн\w*)[ -]?студи|пиксо[оу]|видео[- ]?сос|ю[еэ]2')
study=rx(r'research|survey|evaluat|сравн|выбор|выбира|обзор|исслед|кандидат|benchmark|bench[-_. /]|sota|compar|tradeoff|matrix|frontier|leaderboard|decision|alternative|эксперимент|альтернатив|бенч|vs[._ -]')
engine=rx(r'\b(?:tts|asr|stt|diarization|ggml|gguf|onnx|cuda|vocoder|roformer|demucs|rnnoise|parakeet|whisper|sherpa|lipsync|aligner|voicebox|qwentts|vits|kokoro|ruaccent|espeak|chatterbox|silero|soulx|rvc|midi|musicgen|stable[- ]diffusion|music3|f5-tts|audioldm|wav2vec|diffusers)\b|синтез.{0,15}реч|распознаван.{0,15}реч|вокал|озвучк|голосов\w+ модел|движк|вокодер|шумоподав|сепарац|генераци.{0,15}музык')
interim=rx(r'brief|handoff|notes?|feedback|lesson|plan|draft|review|report|audit|checklist|proposal|spike|experiment|task|result|progress|prototype|prototype|тест|план|чернов|отч[её]т|итог|ревью|передач|trial|evidence|round|iteration|decision')
skip=rx(r'^(?:\.git|target|_targets|node_modules|__pycache__|\.venv|venv|site-packages|\.next|\.nuxt|\.cache|\.cargo|bin|obj|cmakefiles|webview-data|\.playwright-mcp|kb-audit-1216|vault-rebuild|second-brain-tg-1212|\.gh-config|\.ssh|\.aws|\.hf-cache|\.local|\.pnpm-store|\.rustup)$|supervisor|^target[-_]|[-_]target$|^\.env|credentials|secrets?[-_.]|password|cookies|access[-_]?token|private[-_]key|auth\.json')
docs=set('.md .markdown .mdx .rst .txt .org .adoc .diff .patch .tex .qmd .ipynb .csv .tsv'.split())
extra=set('.json .jsonl .yaml .yml .log .html .toml .ps1 .sh .py .pdf .docx .xlsx .odt .pptx .rtf'.split())
roots=[]
def add(p,mode):
 if p.is_dir():roots.append((p,mode))
for p in [u/'.claude/agent-memory']:add(p,'owned')
for x in ['.claude/skills','.claude/agents','.claude/plans','.claude/commands','.claude/rules','.claude/scheduled-tasks','.codex/memories','.codex/memory/claude-import/memory','.agents/skills','.codex/skills','.codex/worktrees','Documents','Desktop']:add(u/x,'shared')
for p in (u/'.claude/projects').glob('*/memory'):add(p,'owned' if specific.search(p.parent.name) else 'shared')
for p in [P('D:/Projects/claude-skills'),P('F:/codex-worktrees'),P('D:/Projects/Codex-skills')]:add(p,'shared')
add(t,'workspace')
for p in [P('D:/Projects/videosos')]:add(p,'owned')
for drive in ['C:/','E:/','G:/','F:/AI','D:/Projects','D:/AI']:
 for p in P(drive).iterdir():
  if specific.search(p.name) or rx(r'^(?:legacy-review-|studio-(?:qa|build|archive)|mm3-|yue-)').search(p.name):add(p,'owned')
if focus:
 roots=[(p,m) for p,m in roots if m=='owned' or p.name in ('claude-skills','agents','skills','memory','agent-memory','memories','rules','plans','commands')]
 for p in (t/'superpowers').iterdir():
  if p.is_dir() and (specific.search(p.name) or p.name in ('cluster','drama3','gta-v-dubbing','dubstudio-longform','voices','ace-studio','minimax-studio')):add(p,'owned')
 for name in ('music-studios','memory','claude-memory','research','_research_pvt','docs','agent_input'):add(t/name,'owned' if name=='music-studios' else 'shared')
counts=collections.Counter(); seen=set()
def record(file,**d):file.write(json.dumps(d,ensure_ascii=False)+'\n')
def error(e):record(err,path=e.filename,why=str(e))
with (out/'files.jsonl').open('w',encoding='utf8') as log,(out/'exceptions.jsonl').open('w',encoding='utf8') as err:
 for root,mode in roots:
  print(root,mode,flush=True)
  for parent,dirs,names in os.walk(root,onerror=error):
   q=P(parent)
   def keep(n):
    if skip.search(n):return False
    try:return not (os.lstat(q/n).st_file_attributes&1024)
    except OSError as e:error(e);return False
   dirs[:]=[n for n in dirs if keep(n) and not(focus and n.lower() in {'third_party','thirdparty','node_modules','vendor','dist','_targets','build','.next','_deps','_refs','_ab','_dev'})]
   here=q.relative_to(root).as_posix()
   owned=mode=='owned' or specific.search(here) or rx(r'^superpowers/(cluster|drama3|gta-v-dubbing|dubstudio-longform|voices)(/|$)').search(here)
   for n in names:
    ext=os.path.splitext(n)[1].lower()
    if ext not in docs|extra or skip.search(n):continue
    p=q/n;path=str(p)
    strong=owned or specific.search(n) or n.lower()=='hub-admin.md'
    if ext in extra and not (strong or study.search(n) or interim.search(n)):continue
    if ext in ('.json','.jsonl','.html','.log','.toml','.yaml','.yml','.py','.sh','.ps1') and not (study.search(n) or interim.search(n) or engine.search(n) or re.search('skill|memory|research|studio-iteration-scripts',here,re.I) or ('qa' in str(root).lower())):continue
    if path in seen:continue
    seen.add(path)
    try:
     st=p.lstat()
     if st.st_file_attributes&(1024|4096|0x40000|0x400000):record(err,path=path,why='link/offline');continue
     if st.st_size==0:continue
     if st.st_size>32000000:record(err,path=path,why='large',size=st.st_size);continue
     raw=p.read_bytes()
    except OSError as e:error(e);continue
    counts['examined']+=1
    try:s=raw.decode('utf-8-sig')
    except UnicodeError:
     if raw.startswith((b'\xff\xfe',b'\xfe\xff')):s=raw.decode('utf16',errors='replace')
     else:s=''
    if not s and not strong and not study.search(n):continue
    research=bool(study.search(n+' '+s[:1000]) or study.search(here))
    if strong:why='project'
    elif specific.search(s):why='mention'
    elif research and engine.search(n+' '+s):why='engine-review'
    else:continue
    h=sha(raw);mapped=by.get(h[:12],[]) if h in prev else []
    if n.lower()=='contract.md' and s.strip()==contract:mapped=['projects/studio-contract.md']
    typ='research' if research else 'intermediate' if interim.search(n) else 'other'
    if 'agent-memory' in path or '\\memory\\' in path or '\\memories\\' in path:typ='memory'
    if 'skills' in path or '\\.claude\\agents\\' in path:typ='skill'
    counts[typ]+=1;counts['known' if mapped else 'check']+=1
    record(log,path=path,root=str(root),reason=why,kind=typ,sha=h,size=len(raw),modified=st.st_mtime_ns,prior=mapped,text=bool(s and '\0' not in s))
  log.flush()
print(counts)
(out/'roots.json').write_text(json.dumps([(str(p),m) for p,m in roots],ensure_ascii=False,indent=2),'utf8')

