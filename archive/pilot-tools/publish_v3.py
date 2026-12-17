from expand_local import *
import os
root=b.parent/'studios';dest=root/'knowledge-v3';R=b/'curated-v3'
assert len([p for p in root.rglob('*.md') if dest not in p.parents])==10886
rows=j.loads((meta/'ledger-v3.json').read_bytes())
files={r[2]:r[3] for r in rows if r[1]=='indexed-source'}
assert len(files)==25489
releases={}
for p in (meta/'github').glob('*/releases.json'):
 for r in j.loads(p.read_bytes()):releases[p.parent.name+'-'+hashlib.sha1(r['tag_name'].encode()).hexdigest()[:12]]=r
manifest=[];timeinfo={}
descriptions={'issues':'Обращение пользователя','pull-requests':'Изменения в проекте','releases':'Релиз','issue-topics':'Похожие обращения','issue-history':'История обращений','superpowers':'Рабочие материалы','projects':'Проект','skills':'Навык','project-notes':'Заметки проекта','memory':'Память','catalog':'Каталог','codex':'Диалог','pixoo':'Pixoo Studio','changelogs':'История версий'}
for rel,checksum in files.items():
 raw=(R/rel).read_bytes();assert hashlib.sha256(raw).hexdigest()==checksum
 t=raw.decode();group=P(rel).parent.name;hdr=t.splitlines()[0].lstrip('# ').strip()
 fields={'kind':group}
 if group=='releases':
  r=releases.get(P(rel).stem.rsplit('-',1)[0])
  if r:
   fields.update(release=r['tag_name'],published_at=r.get('published_at'),created_at=r.get('created_at'))
   t=t.replace('\n','\nОпубликовано: '+str(r.get('published_at') or 'нет даты публикации')+'\n',1)
 elif group=='codex':
  dates=re.findall(r'(?m)^## (\d\d\d\d-\d\d-\d\dT[^ ]{6,40}) ',t)
  if dates:fields.update(first_message=dates[0],last_message=dates[-1])
 elif group in ('pull-requests','issues'):
  for typ,dtm in re.findall(r'(Открыто|Закрыто|Merge): (\d{4}-\d\d-\d\dT[\d:.-]+Z)',t):
   fields[{'Открыто':'created_at','Закрыто':'closed_at','Merge':'merged_at'}[typ]]=dtm
 if len(t)<150:t+='\n\nМатериал: '+descriptions[group]+'. Источник: '+P(rel).name+'. Короткая запись сохранена без дополнения содержания.'
 if group in ('issues','pull-requests','releases','codex','issue-history','issue-topics','catalog'):
  t='# '+descriptions[group]+' · '+t.removeprefix('# ')
 else:
  top=t.split('\n',1)
  if len(top)==2:t=top[0]+'\nИсточник: '+descriptions[group]+'.\n'+top[1]
 data=('---\n'+'\n'.join(k+': '+j.dumps(v).decode() for k,v in fields.items())+'\n---\n'+t+'\n').encode()
 f=dest/rel;f.parent.mkdir(parents=True,exist_ok=True)
 if f.exists():assert f.read_bytes()==data
 else:
  tmp=f.with_suffix('.incoming');tmp.write_bytes(data);tmp.rename(f)
 manifest.append([rel,hashlib.sha256(data).hexdigest(),fields])
(meta/'published-v3.json').write_bytes(j.dumps(manifest))
print('added',len(manifest),Counter(r[2]['kind'] for r in manifest if len(r[2])>1),flush=True)
