"""Local retrieval evaluation. Never passes an answer, path or keyword to the search client."""
from pathlib import Path
import hashlib,json,sqlite3,subprocess,os,sys,statistics,time,urllib.request
base=Path(__file__).resolve().parent
b=Path('F:/AI/Wenlan')
root=b/'studios-context'
gold=base/'gold.json'
if hashlib.sha256(gold.read_bytes()).hexdigest() != (base/'gold.sha256').read_text().strip():raise ValueError('gold changed')
keys=json.loads(gold.read_text('utf8'))
queries=json.loads((base/'queries.json').read_text('utf8'))
assert queries==[dict(id=x['id'],query=x['query']) for x in keys]
db=sqlite3.connect((root/'memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True,timeout=30)
def src(p):return 'obsidian-studios::'+p+'::'
def norm(x):return ' '.join(x.casefold().split())
def check():
 counts=db.execute('select count(*),count(embedding) from memories').fetchone()
 print('Indexed:',counts[1],'/',counts[0])
 misses=[]
 for row in keys:
  for ref in row['refs']:
   path=Path(ref['file'])
   if hashlib.sha256(path.read_bytes()).hexdigest()!=ref['sha256']:raise ValueError('source changed '+row['id'])
   prefix=src(ref['file'])
   texts=[t for t, in db.execute('select content from memories where source_id>=? and source_id<?',(prefix,prefix+'\uffff'))]
   if not any(norm(row['anchor']) in norm(t) for t in texts):misses.append([row['id'],path.name,len(texts)])
 print('No literal answer marker in a single indexed fragment:',misses)
 return counts
total,done=check()
if '--check' in sys.argv:sys.exit(0)
if total!=done or total<605010:sys.exit('Index incomplete: no test queries issued.')
db.close()
opener=urllib.request.build_opener(urllib.request.ProxyHandler({}))
with opener.open('http://127.0.0.1:17879/api/health',timeout=4) as r:assert Path(json.load(r)['data_root'])==root
env=dict(os.environ,WENLAN_DATA_DIR=str(root),WENLAN_HOME=str(b/'home'),HF_HOME=str(b/'models'))
env['PATH']=str(b/'bin')+';'+env['PATH']
results=[]
for q in queries:
 p=subprocess.run([str(b/'bin/wenlan.exe'),'recall',q['query'],'--all-spaces','-l','10'],capture_output=True,timeout=60,check=True,env=env)
 r=json.loads(p.stdout)
 results.append(dict(id=q['id'],elapsed=r['took_ms'],hits=[{k:x.get(k) for k in ('id','source_id','content','score')} for x in r['results']]))
byid={x['id']:x for x in keys}
out=base/time.strftime('context-%Y%m%d-%H%M%S');out.mkdir()
(out/'hits.json').write_text(json.dumps(results,ensure_ascii=False,indent=2),'utf8')
lines=['# Проверка поиска Wenlan','','Строгая метрика: нужный файл + контрольный фрагмент текста. Другие правильные источники нужно проверить вручную. Это не оценка ответа LLM.','']
for row in results:
 g=byid[row['id']]
 def ranks(ref,strict):
  return [i for i,x in enumerate(row['hits'],1) if (x.get('source_id') or '').removeprefix('obsidian-studios::').split('::')[0].casefold()==ref['file'].casefold() and (not strict or norm(g['anchor']) in norm(x['content'] or ''))]
 row['docs']=[min(ranks(ref,False),default=99) for ref in g['refs']]
 row['strict']=[min(ranks(ref,True),default=99) for ref in g['refs']]
for k in (1,5,10):
 lines.append(f"- Топ-{k}, из {len(results)}: один нужный источник — {sum(min(r['docs'])<=k for r in results)}; источник с маркером — {sum(min(r['strict'])<=k for r in results)}; все источники с маркером — {sum(max(r['strict'])<=k for r in results)}.")
lines.append(f"- Медиана времени Wenlan: {statistics.median(r['elapsed'] for r in results):.0f} мс.")
for r in results:
 g=byid[r['id']]
 lines.extend(['',f"## {r['id']} · {g['query']}",g['answer'],'','Позиции эталонных фрагментов: '+', '.join(str(x) if x!=99 else 'нет в топ-10' for x in r['strict'])])
(out/'report.md').write_text('\n'.join(lines),'utf8')
print(out);print('\n'.join(lines[:8]))
