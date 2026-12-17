from expand_local import *
p=next((home/'.codex/sessions/2026/12/12').glob('*00000000-0000-0000-0000-000000000000.jsonl'))
rows=[]
for l in p.open('rb'):
 if b'"item_completed"' not in l[:350]:continue
 a=j.loads(l);v=a.get('payload',{});i=v.get('item',{})
 if a['type']!='event_msg' or i.get('type') not in ('UserMessage','AgentMessage'):continue
 t='\n'.join(x['text'] for x in i['content'] if x.get('type') in ('text','Text') and x.get('text'))
 if t:rows.append([a['timestamp'],i['type'],sanitize(t)])
(meta/'session-plan-1216.md').write_text('\n\n'.join('## '+ts+' '+kind+'\n'+t for ts,kind,t in rows),'utf8')
print(len(rows),rows[-1][0])
print('\n'.join(r[2].split('## My request:')[-1].strip()[:103] for r in rows if r[1]=='UserMessage')[-1350:])
