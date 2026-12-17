from pathlib import Path as P
import json,hashlib,sqlite3,collections,re,sys
sys.stdout.reconfigure(encoding='utf8')
base=P('F:/AI/Wenlan');root=base/'studios';stage=base/'wiki-stage'
out=stage/'graph17';out.mkdir(exist_ok=True)
db=sqlite3.connect((base/'studios-giga/memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
sha=lambda data:hashlib.sha256(data).hexdigest()
edges={};missing=[];sourcehash={}
def add(a,b,rel,ev,why):
 key=(a,b,rel)
 if key in edges:return
 path=ev['path']
 if path not in sourcehash:sourcehash[path]=sha((root/path).read_bytes())
 assert sourcehash[path]==ev['source_sha']
 if not db.execute("select 1 from memories where source_id=? and source='memory' and embedding is not null",(ev['memory'],)).fetchone():
  missing.append([path,rel,'unindexed']);return
 edges[key]={'from':dict(zip(['kind','name'],a)),'to':dict(zip(['kind','name'],b)),'type':rel,'memory':ev['memory'],'path':path,'sha':sourcehash[path],'reason':why}
def project(n):return ('project',n.lower())
def engine(n):return ('engine',n)
def ticket(r,n):return ('issue',f'{r} #{n}')
def pr(r,n):return ('pull_request',f'{r} · PR №{n}')
def release(r,n):return ('release',f'{r} {n}')
def chunks(h):
 for p in sorted((root/'knowledge-v3/projects').glob('*-'+h[:12]+'-*.md')):
  pre=f'obsidian-studios::{p}::'
  for sid,t in db.execute("select source_id,content from memories where source_id>=? and source_id<? and embedding is not null order by source_id",(pre,pre+'z')):
   yield dict(memory=sid,path=p.relative_to(root).as_posix(),source_sha=sha(p.read_bytes())),t
def catalogue(p,a):
 h=sha(p.read_bytes());rows=list(chunks(h))
 if not rows:missing.append([str(p),'unindexed manifest']);return
 app=project(a['product']);seq=a.get('sequence',a.get('revision'))
 def source(token):
  for ev,t in rows:
   if json.dumps(token,ensure_ascii=False) in t:return ev
  missing.append([str(p),token,'no exact source'])
 def link(x,y,typ,token):
  ev=source(token)
  if ev:add(x,y,typ,ev,f"{a['product']} · каталог {seq} · {token}")
 for name in sorted(a.get('engines',{}) if isinstance(a.get('engines'),dict) else {e['engine'] for e in a.get('engines',[])}):
  link(app,engine(name),'declares_engine',name)
 for name,sets in (a.get('sets') or {}).items() if isinstance(a.get('sets'),dict) else []:
  link(app,engine(name),'offers_engine_sets',name)
  for s in sets:
   title=s.get('label',{});title=title.get('ru') or title.get('en') if isinstance(title,dict) else title
   link(engine(name),('model_set',f"{title or s['id']} [{s['id']}]"),'has_model_set',s['id'])
 for s in a.get('sets',[]) if isinstance(a.get('sets'),list) else []:
  link(app,('model_set',f"{s.get('name') or s['id']} [{s['id']}]"),'offers_model_set',s['id'])
 for name,v in a.get('components',{}).items():
  link(app,('component',name),'declares_component',name)
  for repo in re.findall(r'https://github.com/([\w.-]+/[\w.-]+)/releases/download/',json.dumps(v)):
   ev=next((ev for ev,t in rows if '/'+repo+'/releases/download/' in t),None)
   if ev:add(('component',name),('repository',repo),'downloads_from',ev,f'Каталог {seq}: источник загрузки компонента {name}')
catalogs={}
for p in P('music-studios').glob('*/docs/components/*/components.json'):
 a=json.loads(p.read_bytes());n=a['product'];v=a.get('sequence',a.get('revision',0))
 if n not in catalogs or v>catalogs[n][0]:catalogs[n]=(v,p,a)
for v,p,a in catalogs.values():catalogue(p,a)
for p in P('music-studios').glob('*/engines/**/engine-*.json'):
 a=json.loads(p.read_bytes());repo=(a.get('engine')or a).get('repository','').removesuffix('.git')
 if not repo.startswith('https://github.com/'):continue
 rows=list(chunks(sha(p.read_bytes())))
 ev=next((ev for ev,t in rows if repo in t),None)
 if ev:
  name=p.relative_to('music-studios').parts[0]
  if 'studio' not in name.lower():continue
  add(project(name),('repository',repo.split('github.com/')[1]),'experimental_engine_source' if a.get('status')=='experimental' else 'engine_source',ev,f"Манифест {p.name} · {a.get('id','')}")
h=json.loads((stage/'topic-v1/classified-history.json').read_bytes())
for x in h['issues']:
 r=x['repo'];n=x['number'];issue=ticket(r,n)
 add(project(r),issue,'has_issue',x['evidence'][0],f"Обращение от {x['opened']}")
 for e in x['events']:
  k=e['kind'];ev=e['evidence'][-1]
  if k=='fix_pr':add(pr(r,e['pr']),issue,'references_fix_for',ev,'Заявлено исправление, не доказательство результата')
  if k=='mention':
   source=next((z for z in e['evidence'] if '/releases/' in z['path']),None)
   if source:add(release(r,e['tag']),pr(r,e['target']) if e['via']=='pr' else issue,'mentions',source,'Явное упоминание в релизе')
  if k=='followup':
   add(issue,ticket(r,e['other']),'follows_up_on',ev,'Повторное обращение, не доказательство регрессии')
   add(issue,pr(r,e['pr']),'mentions',ev,'Ссылка на PR')
for x in h['cross']:
 source=next((z for z in x['evidence'] if '/releases/' in z['path']),None)
 if source:add(release(x['repo'],x['tag']),ticket(x['target'],x['number']),'mentions',source,'Межпроектная ссылка в релизе')
types={'model_set':'technology','engine':'technology','repository':'project','component':'technology','project':'project','issue':'concept','release':'concept','pull_request':'concept'}
predicates={'has_issue':'discussed_in','mentions':'discussed_in','references_fix_for':'discussed_in','follows_up_on':'related_to','engine_source':'uses','experimental_engine_source':'related_to','declares_engine':'uses','offers_engine_sets':'uses','offers_model_set':'uses','has_model_set':'uses','declares_component':'uses','downloads_from':'depends_on'}
for edge in edges.values():
 for side in ['from','to']:
  node=edge[side];node['category']=node['kind'];node['kind']=types[node['category']]
  if node['category']=='repository':node['name']=node['name'].replace('/',' · ')
  if node['category']=='model_set' and 'has_model_set'==edge['type']:
   node['name']='Набор '+node['name'].rsplit('[',1)[1].removesuffix(']')
 edge['predicate']=edge['type']
 if edge['type']=='mentions':
  edge['from'],edge['to']=edge['to'],edge['from']
 if edge['type']=='references_fix_for':
  edge['from'],edge['to']=edge['to'],edge['from']
 edge['type']=predicates[edge['type']]
for name,obj in [('edges',list(edges.values())),('missing',missing)]:
 (out/(name+'.json')).write_text(json.dumps(obj,ensure_ascii=False,indent=1),'utf8')
print(len(edges),collections.Counter(k for _,_,k in edges),'missing',len(missing),missing[:2])

