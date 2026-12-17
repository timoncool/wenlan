import subprocess,json,re,concurrent.futures as cf,io,zipfile
from pathlib import Path
base=Path('kb-audit-1216/independent')
def gh(route):return subprocess.check_output(['gh','api',route],timeout=100)
def check(name):
 try:
  g=json.loads(gh('repos/'+name));sha=json.loads(gh(f'repos/{name}/commits/'+g['default_branch']))['sha']
  tree=json.loads(gh(f'repos/{name}/git/trees/{sha}?recursive=1'))['tree']
  candidates=[i['path'] for i in tree if i['path'].endswith('.rs') and re.search(r'(codex|claude|session.*pars|rollout|transcript)',i['path'],re.I) and i.get('size',0)<2000000]
  if len(candidates)>20:candidates=[x for x in candidates if re.search('parser|decode|connectors/codex.rs|source[s]?/codex.rs|provider[s]?/codex.rs|rollout|/codex[./]',x)][:14]
  info={'name':name,'sha':sha,'stars':g['stargazers_count'],'license':(g['license'] or {}).get('spdx_id'),'files':{}}
  import base64
  for f in candidates[:18]:
   try:
    raw=json.loads(gh('repos/'+name+'/contents/'+f+'?ref='+sha))
    txt=base64.b64decode(raw['content']).decode()
    if not txt:continue
    hits={k:[n+1 for n,l in enumerate(txt.splitlines()) if k in l][:5] for k in ['thread_history','thread_items','state_5','UserMessage','item_completed','response_item','tool_result','isSidechain','parentUuid','subagents','archived_sessions','spawn','resume','rollout_ordinal']}
    info['files'][f]={k:v for k,v in hits.items() if v}
    (base/(name.replace('/','__')+'__'+f.replace('/','__'))).write_text(txt,'utf8')
   except Exception:pass
  (base/(name.replace('/','__')+'.json')).write_text(json.dumps(info,indent=1),'utf8')
  print(name,info['stars'],len(info['files']),sorted(set(k for v in info['files'].values() for k in v)),flush=True)
 except Exception as e:print(name,str(e)[:90],flush=True)
with cf.ThreadPoolExecutor(4) as pool:list(pool.map(check,'raine/claude-history skillsynchq/txcript nicosuave/memex majiayu000/agent-sessions handyutils/sctxx chad-loder/tx-rs ahundt/ai-session-search agentpmhq/rogrep Dicklesworthstone/coding_agent_session_search atuinsh/atuin LokiQ0713/cc-token-usage'.split()))
