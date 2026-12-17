from expand_local import *
from collections import defaultdict,Counter
from repo_refs import references
def nums(t):
 return {n for name,n in references(t,repo) if name==repo.casefold()}
issues=[];stats=Counter();evidence=[]
for repo in repos:
 folder=d/repo
 def read(k):return j.loads((folder/(k+'.json')).read_bytes())
 allitems=read('issues');rels=read('releases');comments=defaultdict(list)
 for c in read('issues-comments'):comments[int(c['issue_url'].split('/')[-1])].append(c)
 mentions=defaultdict(list);prfix=defaultdict(set);via=defaultdict(set)
 for rel in rels:
  tag=rel['tag_name'];date=rel.get('published_at') or rel['created_at'];body=rel.get('body') or ''
  mode='Упоминание'
  for l in body.splitlines():
   if l.lstrip().startswith('#'):mode='Исправления' if re.search('fix|исправ',l,re.I) else 'Упоминание'
   if rel.get('draft'):continue
   for n in nums(l):mentions[n].append(dict(tag=tag,date=date[:10],type=mode,url=rel['html_url'],text=l[:750]))
  write('releases',repo+'-'+hashlib.sha1(tag.encode()).hexdigest()[:12],repo+' • '+tag+' • '+date[:10],rel['html_url']+'\n'+str(rel.get('name') or '')+'\n'+body);stats['releases']+=1
 for pr in allitems:
  if not pr.get('pr') or not pr.get('merged_at'):continue
  for n in re.findall(r'(?i)\b(?:fix(?:es|ed)?|close[sd]?|resolve[sd]?)\s*:?\s*(?:#|https://github.com/timoncool/'+re.escape(repo)+r'/issues/)(\d+)',pr.get('body') or ''):
   prfix[pr['number']].add(int(n));via[int(n)].add(pr['number'])
 for it in allitems:
  num=it['number'];ispr=bool(it.get('pr'));url=it['html_url'];title=it['title'];body=it.get('body') or ''
  stats['pr' if ispr else 'issues']+=1
  thread=comments[num];stats['comments']+=len(thread)
  t=[] if ispr else read('issues-'+str(num)+'-timeline')
  timeline=[];dates=[]
  for e in t:
   ev=e.get('event')
   if ev in ['commented','subscribed','unsubscribed','mentioned']:continue
   when=(e.get('created_at') or '')[:10];timeline.append(' '.join([when,ev or '',e.get('by') or '',e.get('via') or '',e.get('commit_id') or '']))
   if ev=='reopened':dates.append(when)
  links=[dict(x,via=num) for x in mentions[num]]
  for pr in via[num]:links.extend(dict(x,via=pr) for x in mentions[pr])
  def formatrel(x):return f"{x['date']} {x['tag']} — {x['type']}, ссылка #{x['via']} • {x['url']}\n{x['text']}"
  info=f"{url}\nОткрыто: {it['created_at']} · {it.get('by')} · {it['state']} · {it.get('state_reason') or ''} · {', '.join(it['labels'])}\n"
  info+='Закрыто: '+str(it.get('closed_at') or 'нет')+' · Merge: '+str(it.get('merged_at') or 'нет')+'\n\n'+body
  if timeline:info+='\n\n## События\n'+'\n'.join(timeline)
  if links:info+='\n\n## Релизы и ссылки (упоминание само по себе не доказывает исправление)\n'+'\n'.join(map(formatrel,links))
  for c in thread:info+='\n\n## '+c['created_at']+' '+str(c.get('by'))+' '+c['html_url']+'\n'+str(c.get('body') or '')
  write('pull-requests' if ispr else 'issues',repo+'-'+str(num),repo+' #'+str(num)+' '+title,info)
  if not ispr:
   reasons=[(p,n) for p in nums(title+' '+body) for n in prfix[p] if n!=num and any(x['date']<=it['created_at'][:10] for x in mentions[p])]
   if reasons:evidence.append((repo,num,reasons))
   issues.append(dict(repo=repo,id=num,date=it['created_at'][:10],title=title,url=url,by=it['by'],state=it['state'],text=body[:1600],labels=it['labels'],reopens=dates,releases=links,fix_prs=sorted(via[num]),followups=reasons))
   stats['links']+=bool(links);stats['reopened']+=bool(dates)
(meta/'issue-cards.json').write_bytes(j.dumps(issues));print(stats,'followups',evidence[:15],flush=True)
