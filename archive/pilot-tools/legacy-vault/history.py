from studios import *
from collections import Counter,defaultdict
patterns={
'yue2-studio':r'yue[- ._]?2|ю[эе][- ]?2|юэту|юешк|юешк',
'ace-step-cpp-studio':r'ace[- _]?step|ace[- _]studio|эйс[- ]?ст[еэ]п|эйс[- ]?студи',
'minimax-music3-studio':r'minimax[-_ ]*(?:music|studio)|music[- ]?3[- ]?studio|минимакс.{0,16}(?:муз|студ)|\bmm3\b',
'dub-studio':r'dub[-_ ]?(?:studio|engine|tcpp|captions|core|server|asr|sep|ocr)|(?:даб|дубляж)[- ]?студи|студи.{0,8}дубляж|shorts-dub',
'speech-studio':r'speech[-_ ]?(?:studio|server|engines|text|setup)|спич[- ]?студи|студи.{0,10}озвуч',
'art-studio':r'\bart[-_ ]?studio|арт[-_ ]?студи|art-engine-sdcpp|art-server|артстуд',
'bulka':r'\bbulka\b|булк[аиуойе]\b.{0,35}(?:трек|студи|strudel|звук|музык)|\bбулк[аиуойе]\b(?=.{0,80}булк)',
'dungeon-ultimate':r'dungeon[-_ ]?ultimate|open[-_ ]?dungeon|данж[ео]?н',
'studio-hub':r'studio[-_ ]?hub|хаб.{0,10}студи',
'studios':r'music[-_ ]?studios?|music-studio-core|audio\.cpp|transcribe\.cpp|qwentts\.cpp|hot[- ]step[- ]cpp|(?:музыкальн\w*|наши\w*|мо[ияё]\w*|все\w*|тр[её]х|общ\w*)\s+студи|студи[ияйюе]\w*.{0,28}(?:движ|релиз|музык|озвуч|вокал|хаб|таури|tauri)|studio[-_]iteration'}
rx={k:re.compile(p,re.I) for k,p in patterns.items()}
def classify(t):return [k for k,r in rx.items() if r.search(t)]
def pieces(a,n=48000):
 s='';keys=[]
 for k,t in a:
  if s and len(s)+len(t)>n:yield s,keys;s='';keys=[]
  s+='\n['+k+'] '+t;keys.append(k)
 if s:yield s,keys
refs=V/'references';work=B/'studio-input';work.mkdir(exist_ok=True)
rows=[];jobs={};detail=defaultdict(list);stats=Counter()
def make(k,a,typ):
 for t,keys in pieces(a):
  tag=digest(t)[:16];write(work/(tag+'.txt'),t)
  jobs[tag]=[k,typ,keys]
def chats():
 db=sqlite3.connect((B/'memory.sqlite').as_uri()+'?immutable=1',uri=True)
 for id,kind,name,path in db.execute("select * from (select id,kind,name,path from src where kind like 'Claude%') order by id"):
  chunks=db.execute('select seq,body from part where src=? order by seq',(id,)).fetchall()
  base=classify(name+' '+path);hit={n:classify(t) for n,t in chunks}
  tags=Counter(base)
  for a in hit.values():tags.update(a)
  if not tags:continue
  sid=id.replace(':','-')
  safe=clean(name).replace('\n',' ')[:115]
  selected={n for n,a in hit.items() if a}
  link=refs/'claude'/(sid+'.md')
  write(link,'# '+safe+'\n\nИсточник: '+path+'\n\n'+'\n\n'.join('## '+str(n)+'\n'+b for n,b in chunks))
  rows.append([sid,kind.replace('Claude Web','Claude export'),safe,len(chunks),len(selected),dict(tags),path])
  stats[kind]+=1
  last=None
  for n,t in chunks:
   a=hit[n]
   if a:last=n
   if a or base and len(chunks)<80 or n-1 in selected or n+1 in selected or len(selected)>=len(chunks)*.25:
    bucket=a[0] if len(a)==1 else 'studios' if a else (hit.get(n-1) or hit.get(n+1) or list(tags))[0]
    detail[bucket].append((sid+'#'+str(n),t))
    stats['selected']+=1
 print('archive',stats,flush=True)
 for k,a in detail.items():make(k,a,'claude')
 write(B/'studios-chats.json',j.dumps(rows,option=j.OPT_INDENT_2).decode())
def notes():
 files=defaultdict(list);catalog=[];seen=set()
 dirs={'ace-step-studio':'ace-step-cpp-studio','ace-studio':'ace-step-cpp-studio','art-studio':'art-studio','bulka':'bulka','dub-studio':'dub-studio','dubstudio-longform':'dub-studio','dungeon-ultimate':'dungeon-ultimate','minimax-studio':'minimax-music3-studio','speech-studio':'speech-studio','studio-hub':'studio-hub','transcribe-cpp':'transcribe-cpp','yue2-studio':'yue2-studio','game-dub':'game-dub'}
 for d,k in dirs.items():files[k]+=list((S/d).rglob('*.md'))
 for f in list((H/'.claude/projects').glob('*/memory/*.md'))+list((H/'.claude/skills').glob('*/SKILL.md'))+list(T.glob('*.md')):
  a=classify(f.as_posix().replace('_','-'))
  if a:files[a[0]].append(f)
 for k,ff in files.items():
  a=[]
  for f in sorted(ff):
   if f.is_symlink():continue
   t=trim(f.read_text(encoding='utf8',errors='replace'))
   sha=digest(t)
   if not t or sha in seen:continue
   seen.add(sha);sid='doc-'+sha[:14]
   raw=any(x in f.parts for x in ['raw','briefs','replies-3.7.0','2026-11-19-evidence','release-notes-en','ab-test'])
   catalog.append([sid,k,str(f),len(t),raw])
   if raw:continue
   for n in range(0,len(t),15500):a.append((sid+'#'+str(n),f.name+'\n'+t[n:n+15500]))
  make(k,a,'docs')
 write(B/'studios-notes.json',j.dumps(catalog).decode())
 print('notes',len(catalog),sum(not x[-1] for x in catalog),flush=True)
if __name__=='__main__':
 chats();notes()
 write(B/'studios-jobs.json',j.dumps(jobs).decode())
 print('input batches',Counter(x[1] for x in jobs.values()))

