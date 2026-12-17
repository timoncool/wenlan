from expand_local import *
import collections,os
D=b/'documents';R=b/'curated-v3';R.mkdir(exist_ok=True)
def get(p):return j.loads(p.read_bytes())
def sha(x):return hashlib.sha256(x).hexdigest()
ledger=[];stats=Counter();saved={};groups=defaultdict(list)
def store(group,name,body,ref):
 data=body.strip().encode()
 if not data:raise ValueError(name)
 digest=sha(data)
 if digest in saved:ledger.append([ref,'alias',saved[digest]]);stats['aliases']+=1;return
 f=R/group/(name+'.md');f.parent.mkdir(exist_ok=True)
 if f.exists() and f.read_bytes()!=data:raise ValueError(f)
 if not f.exists():f.write_bytes(data)
 where=str(f.relative_to(R));saved[digest]=where;ledger.append([ref,'indexed-source',where,digest]);stats[group]+=1
def turns():
 entries=get(meta/'recovered.json');known={r['id']:r for r in get(meta/'codex-selected.json')}
 seen={};links=[];count=Counter()
 state=db('state_5.sqlite')
 for r in sorted(entries,key=lambda a:(known.get(a['id'],{}).get('agent',True),a['id'])):
  i=r['id']
  if r['state']=='outside':continue
  if not r['count']:ledger.append([i,'interrupted-no-dialogue']);continue
  z=get(meta/'rollout-evidence'/(i+'.json'))
  if r['state']=='candidate':
   labels=set()
   for a in z['turns']:labels.update(tags(a[3][:30000]))
   if not labels:ledger.append([i,'no-studio-in-clean-dialogue']);continue
   r['topics']=sorted(labels)
  label=', '.join(r['topics']);parent=state.execute('select parent_thread_id from thread_spawn_edges where child_thread_id=?',(i,)).fetchone()
  hdr='# '+label+' | Codex | '+('ревью' if known.get(i,{}).get('review') else 'задача агента' if parent else 'обсуждение')+' | '+i
  if parent:hdr+='\nРодительская сессия: '+parent[0]
  records=[];raw=set()
  for via,items in [('event',z['turns']),('other',z['extra'])]:
   for n,stamp,role,t,uid in items:
    if not t.strip():continue
    if role=='user' and t.startswith(('<codex_internal_context','<recommended_plugins','<external_codex_apps','<agent','<image>','<skill>','<user_action','<system','<turn_aborted','<environment','<permissions','<subagent','<app-context','<INSTRUCTIONS','<collaboration_mode','<task-notification','<developer','<context','You are Codex','The following is the Codex')):
     count['technical']+=1;continue
    fp=sha((role+'\0'+t.strip()).encode())
    if via=='other' and fp in raw:count['alternative']+=1;continue
    raw.add(fp);records.append((n,stamp,role,t,fp,via))
  block='';num=0
  def flush():
   if block:store('codex',i+'-%04d'%num,hdr+'\n'+block,i)
  for n,stamp,role,t,fp,via in sorted(records):
   if len(t)>120 and fp in seen:
    links.append([i,n,stamp,fp,*seen[fp]]);count['duplicate']+=1;continue
   if len(block)+len(t)>26000 and block:flush();num+=1;block=''
   seen[fp]=(i,n,num);count[role]+=1
   block+='\n## '+stamp+' '+('пользователь' if role=='user' else 'ответ агента')+(' (дополнение журнала)' if via=='other' else '')+'\n'+t+'\n'
  flush()
  if not block:ledger.append([i,'no-unique-text'])
 (meta/'codex-aliases-v3.json').write_bytes(j.dumps(links));print('turns',count,flush=True)
def github():
 for g in ('issues','pull-requests','releases','issue-history','issue-topics'):
  for f in sorted((D/g).glob('*.md')):
   t=f.read_text('utf8')
   if g=='issue-topics':t='# Группа похожих обращений, не подтверждение общей причины\n'+t
   store(g,f.stem,t,str(f.relative_to(D)))
def files():
 old={}
 for name in ('work','extra'):
  for e in get(b.parent/'audit'/(name+'.json')):old[e[-2]]=e[0]
 aliases={};items=get(meta/'local-files.json')
 for r in items:
  path=r['path'];p=path.replace('\\','/').lower();digest=r['sha']
  if digest in old:ledger.append([path,'existing',old[digest]]);continue
  if not r.get('files'):
   ledger.append([path,'alias-source',r.get('duplicate') or r.get('existing'),digest]);continue
  category=P(r['files'][0]).parts[0];parts=r['files']
  if '/repo-audit/' in p and '/source/' in p:
   groups['сторонние репозитории аудита YuE2'].append(r);continue
  if '/external/' in p and '/audio.cpp/' in p:
   groups['зависимости audio.cpp'].append(r);continue
  if '/examples/codemirror-repl/' in p and p.endswith('.json') and len(parts)>6:
   groups['данные демонстраций Bulka'].append(r);continue
  if '/data/karaoke/' in p and p.endswith('.json'):
   groups['данные караоке YuE2'].append(r);continue
  if '/.claude/worktrees/' in p and category=='projects' and not p.endswith(('.md','.txt','.rst','.mdx','.patch','.diff')):
   groups['исторические рабочие копии YuE2'].append(r);continue
  for rel in parts:
   t=(D/rel).read_text('utf8')
   if not t.strip():raise ValueError(rel)
   store(category,P(rel).stem,t,rel)
 for title,rows in groups.items():
  bydir=defaultdict(list)
  for r in rows:
   path=r['path'].replace('\\','/');key=path.split('/repo-audit/')[-1].split('/source/')[0] if '/repo-audit/' in path else str(P(path).parent)
   bydir[key].append(r)
   ledger.append([r['path'],'inventory-only',title,r['sha'],r['files']])
  lines=['# '+title+' | вспомогательные материалы, не реализация студии','Исходные файлы сохранены отдельно. Каталог и число файлов:']
  for key,entries in sorted(bydir.items()):lines.append('- '+key+' — '+str(len(entries)))
  store('catalog',sha(title.encode())[:10],'\n'.join(lines),title)
  print(title,len(rows),flush=True)
if __name__=='__main__':
 turns();github();files()
 (meta/'ledger-v3.json').write_bytes(j.dumps(ledger))
 print(stats,Counter(r[1] for r in ledger),sum(p.stat().st_size for p in R.rglob('*.md')),flush=True)
