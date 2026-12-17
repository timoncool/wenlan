from pathlib import Path
import ast,json,hashlib,time,statistics,urllib.request,sys
base=Path('F:/AI/Wenlan')
data=base/'audit/studio-test'
out=data/sys.argv[1]
assert sys.argv[1] in ('baseline-v4','after-v4')
out.mkdir(exist_ok=True)
q=json.loads((data/'queries.json').read_bytes())
assert len(q)==35 and all(set(x)=={'id','query'} for x in q)
m=ast.parse(Path(__file__).with_name('meaning.py').read_text('utf8'))
topics=ast.literal_eval(next(x.value for x in m.body if isinstance(x,ast.Assign) and x.targets[0].id=='tests'))
more=[t[0] for t in topics]+[
'Хочу из целой книги сделать озвучку по ролям. Какие готовые части моих программ можно совместить, что каждая делает и что ещё придётся реализовать?',
'У пользователя после обновления в разных приложениях перестал скачиваться ONNX Runtime, код 404. Что общего в этих сбоях и что нужно сохранить при восстановлении?',
'Делаю игру с голосовыми командами персонажам. Откуда взять уже проверенное распознавание и как готовить звук перед отправкой?',
'Как превратить песню в вертикальный ролик с синхронными субтитрами, используя наработки разных проектов? Что уже есть, а что только предлагалось?',
'Какие у меня были повторные обращения по импорту музыкальных данных? Отдели жалобу после релиза от доказанной регрессии.']
q += [dict(id=f'X{i+1:02}',query=t) for i,t in enumerate(more)]
assert len(q)==len({x['id'] for x in q})==46
api='http://127.0.0.1:7878/api/'
client=urllib.request.build_opener(urllib.request.ProxyHandler({}))
assert Path(json.load(client.open(api+'health',timeout=30))['data_root']).resolve()==(base/'studios-giga').resolve()
rows=[]
for x in q:
 p=out/(x['id']+'.json')
 if not p.exists():
  req=urllib.request.Request(api+'memory/search',data=json.dumps(dict(query=x['query'],limit=10)).encode(),headers={'Content-Type':'application/json','x-agent-name':'wenlan-local-wiki'})
  start=time.perf_counter();r=json.load(client.open(req,timeout=120))
  row=dict(**x,elapsed=time.perf_counter()-start,raw=r['results'],supplemental=r.get('supplemental_pages') or [])
  tmp=p.with_suffix('.tmp');tmp.write_text(json.dumps(row,ensure_ascii=False),'utf8');tmp.replace(p)
 row=json.loads(p.read_bytes());assert row['query']==x['query'];rows.append(row)
print(len(rows),sum(bool(x['raw']) for x in rows),sum(bool(x['supplemental']) for x in rows),statistics.median(x['elapsed']for x in rows),max(x['elapsed']for x in rows))
