from expand_local import *
import numpy as np
issues=j.loads((meta/'issue-cards.json').read_bytes())
sim=np.load(meta/'similarity.npy')
from ticket_topics import classify
groups=defaultdict(list);cand=[];recur=[];summary=[]
for i,r in enumerate(issues):
 topic=classify(r)
 r['topic']=topic;groups[topic].append(r)
 for k in range(i):
  x=issues[k]
  if sim[i,k] >= (.65 if r['repo']==x['repo'] else .71):cand.append((float(sim[i,k]),i,k))
def ref(r):return f"{r['date']} [{r['repo']} #{r['id']}]({r['url']}) · {r['state']} · {r['title']}"
def evidence(r):
 lines=[]
 if r['reopens']:lines.append('Переоткрыта: '+', '.join(r['reopens']))
 if r['fix_prs']:lines.append('Явная ссылка на исправление в слитом PR: '+', '.join('#'+str(x) for x in r['fix_prs']))
 for v in r['releases']:
  lines.append(f"{v['date']} [{v['tag']}]({v['url']}) · {v['type']} · через #{v['via']}")
 return list(dict.fromkeys(lines))
intro=['# История обращений по студиям','Количество — уникальные задачи GitHub, не комментарии, люди или подтверждённые баги. Номера уникальны внутри репозитория. Даты UTC. Темы назначены по правилам; пары по Giga — кандидаты на ручную проверку, не объединённые баги. Задача без ссылки на релиз не считается исправленной в ближайшей версии.','']
for label,items in sorted(groups.items(),key=lambda x:-len(x[1])):
 items.sort(key=lambda r:r['date'])
 body=[f"{len(items)} задач по теме, не обязательно одна и та же ошибка. Открыто: {sum(i['state']=='open' for i in items)}. Даты: {items[0]['date']} — {items[-1]['date']}."]
 for r in items:
  body.append('\n- '+ref(r));body.extend('  - '+x for x in evidence(r))
 fs=write('issue-topics',hashlib.sha1(label.encode()).hexdigest()[:10],label,'\n'.join(body))
 intro.append(f"- [{label}](documents/{P(fs[0]).as_posix()}) — {len(items)}")
for sc,i,k in sorted(cand,reverse=True):
 a,c=issues[i],issues[k]
 summary.append(f"- {sc:.3f} · {ref(a)} ↔ {ref(c)}")
for r in issues:
 if r['reopens']:recur.append(ref(r)+'\n'+'\n'.join(evidence(r)))
 for pr,orig in r['followups']:
  old=next((x for x in issues if x['repo']==r['repo'] and x['id']==orig),None)
  if old:recur.append(ref(old)+'\n'+'\n'.join(evidence(old))+'\nНовый отчёт с прямой ссылкой на этот PR: '+ref(r)+'\nСообщение о сохраняющемся симптоме, а не доказательство регрессии.')
write('issue-history','events','Повторные обращения и переоткрытия','\n\n'.join(recur))
intro+=['','## Явные связи','']+recur+['','## Похожие обращения, нужна проверка','']+summary
(b/'issues.md').write_text('\n'.join(intro),'utf8')
(meta/'topics.json').write_bytes(j.dumps(issues))
print(len(groups),len(summary),len(recur))
