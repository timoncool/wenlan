from expand_local import *
import os
def load(name):return j.loads((meta/name).read_bytes())
active=b.parent/'studios/knowledge-v3';original=load('published-v3.json');ledger=load('ledger-v3.json')
if (meta/'published-initial.json').exists():original=load('published-initial.json')
else:(meta/'published-initial.json').write_bytes(j.dumps(original))
pub={r[0]:r for r in original};inv={r[3]:r for r in ledger if r[1]=='inventory-only'}
primary=defaultdict(set)
for r in ledger:
 if r[1]=='alias-source' and r[3] in inv and not re.search(r'(?i)/(\.claude/worktrees|repo-audit|external|data/karaoke|examples/codemirror-repl)/',r[0].replace('\\','/')):primary[r[3]].add(r[0])
def emit(path,text,kind):
 p=active/path;p.parent.mkdir(parents=True,exist_ok=True);data=text.encode()
 if p.exists() and p.read_bytes()!=data:raise ValueError(path)
 if not p.exists():p.write_bytes(data)
 pub[str(path)]=[str(path),hashlib.sha256(data).hexdigest(),dict(kind=kind)]
restored={}
for h,r in inv.items():
 if h not in primary and not ('рабочие копии' in r[2] and P(r[0]).suffix in ('.rs','.ts','.tsx','.cpp','.py','.ps1','.toml','.js','.sh','.css','.html')):continue
 paths=sorted(primary[h]);name=paths[0] if paths else r[0]
 label='Исходник проекта' if paths else 'Историческая рабочая копия YuE2, не подтверждение релиза'
 parts=[]
 for i,rel in enumerate(r[4]):
  raw=(b/'documents'/rel).read_text('utf8');text=raw.split('\n\n',1)[-1]
  if i==0:text=text.removeprefix(r[0]).lstrip()
  path=P('source-aliases')/(P(rel).stem+'-'+h[:8]+'.md')
  emit(path,'# '+label+' | '+P(name).name+'\n\n'+sanitize(name)+'\n\n'+text,'code')
  parts.append(str(path))
 restored[h]=[paths,parts]
(meta/'resolved-aliases.json').write_bytes(j.dumps(restored))
# Exclude only machine vocabulary slices, retained by hash outside the searchable vault.
outside=b/'machine-artifacts';outside.mkdir(exist_ok=True)
names=[]
for rel,h,info in original:
 if not (P(rel).name.startswith('vocab.json-ca10d7e9fb3e-') or P(rel).name.startswith('matrixSansFlipNoteFont.ts-8a34f555357f-')):continue
 p=active/rel;q=outside/p.name
 assert p.parent in (active/'projects',active/'pixoo') and not p.is_symlink()
 if p.exists():
  assert p.resolve()==p and hashlib.sha256(p.read_bytes()).hexdigest()==h and not q.exists()
  p.rename(q)
 assert hashlib.sha256(q.read_bytes()).hexdigest()==h
 del pub[rel];names.append(rel)
for r in load('local-files.json'):
 if r['sha'][:12] not in ['ca10d7e9fb3e','8a34f555357f'] and not r['path'].endswith('crisperwhisper2-turbo\\vocab.json'):continue
 if 'vocab.json' in r['path']:
  name='VibeVoice 1.5B · audio.cpp' if 'audio.cpp' in r['path'] else 'YuE2 · караоке · CrisperWhisper2 Turbo'
  v=j.loads(P(r['path']).read_bytes())
  t=f'# {name} — словарь токенизатора\n\nМашинный ресурс vocab.json содержит {len(v)} записей. Это соответствия между токенами и идентификаторами, а не описание работы модели.'
 else:
  t='# Pixoo Studio · шрифт Matrix Sans Flip Note\n\nТаблица глифов matrixSansFlipNoteFont.ts для рендера Pixopen-RU автоматически создаётся scripts/generate-flip-note-font.mjs. Файл помечен как сгенерированный, вручную не редактируется.'
 emit(P('catalog')/(r['sha'][:16]+'.md'),t+'\n\nИсточник: '+r['path']+'\nSHA-256: '+r['sha']+'\n','resource')
(meta/'published-v3.json').write_bytes(j.dumps(list(pub.values())))
print('restored',len(restored),'machine',len(names),'published',len(pub))
