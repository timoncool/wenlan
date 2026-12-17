from pathlib import Path as P
import hashlib,sys,json
b=P('F:/AI/Wenlan')
def sha(v):return hashlib.sha256(v.encode()).hexdigest()
for path in (b/'wiki-stage').glob('*/*.json'):
 data=json.loads(path.read_bytes())
 keep={'472d':[0,1],'89f5':[1,2,3,4],'1254':[1,2],'8566':[0,2],'bb4c':[0,1,2],'6c46':[0],'5535':[0,1],'3045':[1],'437e':[9],'b2eb':[0,2,3,4],'a1e5':[0]}
 if path.stem[:4] not in keep:continue
 md=path.with_suffix('.md').read_text('utf8')
 assert sha(md)==data['page_hash']
 text=P(data['source']).read_text('utf8')
 assert sha("v1:iq4:14500:"+text)==data['input_hash']
 lines=text.splitlines()
 for f in data['claims']:
  assert f['quote'].strip() in '\n'.join(lines[f['line_start']-1:f['line_end']])
 md=md.replace("в каках кодека","в кадрах кодека").replace("Функция runtime_version определяет установлен ли","Функция runtime_version определяет, установлен ли").replace("После релиза v6.0.0 поступил новый отчёт","В день релиза v6.0.0 поступил новый отчёт")
 facts=[f['text'] for f in data['claims']]
 md='\n\n'.join([md.splitlines()[0]]+[next(l for l in md.splitlines() if facts[i] in l) for i in keep[path.stem[:4]]])+'\n'
 md=md.replace("На всё студию","На всю задачу загрузки").replace("Ранее была","Ранее была")
 dst=b/'studios/technical-wiki'/path.parent.name/path.with_suffix('.md').name
 dst.parent.mkdir(exist_ok=True,parents=True)
 if not dst.exists():
  with dst.open('x',encoding='utf8',newline='\n') as out:out.write(md)
 assert dst.read_text('utf8')==md
 print(dst,len(data['claims']))
