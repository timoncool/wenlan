from base import *
import concurrent.futures as cf, itertools, io
UUID=re.compile(r'[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}',re.I)
def sid(p):
    a=UUID.findall(str(p));return a[0] if a else p.stem
TAGS=re.compile(r'<(system-reminder|environment_context|permissions instructions|INSTRUCTIONS|developer_instructions|ide_opened_file|turn_aborted|user_instructions|local-command-stdout|local-command-caveat|task-notification|guardian_tool_description|hook_additional_context|subagent_notification|collaboration_mode|codex_internal_context|context_compaction|agent_notification|user_shell_command|tools)>.*?</\1>',re.S|re.I)
ANN=re.compile(r'<response-annotations>(.*?)</response-annotations>',re.S)
HEAD=re.compile(r'(?s)^# Response annotations:.*?(?=<response-annotations>)')
def quoted(m):
    try:return '\n'.join('Цитата: '+str(a.get('text',''))+'\nКомментарий: '+str(a.get('annotation','')) for a in j.loads(m[1]))
    except Exception:return m[0]
def clean(s):
    s=ANN.sub(quoted,HEAD.sub('',s))
    s=TAGS.sub('',s).strip()
    if s.startswith(('# AGENTS.md instructions','# AGENTS.md for ','<guardian_', '>>> SENDER USER MESSAGES','Retained source order:', 'Caveat: The messages below','<codex_app','<turn_aborted','<codex_internal','<permissions instructions','<environment_context','<review_mode','<collaboration_mode','<user_shell_command','<task-notification','<local-command-','<hook','<context_compaction')):return ''
    if re.fullmatch(r'(?s)\[Request interrupted[^\]]*]|\s*<image>.*?</image>\s*',s):return ''
    return canon(s)
def content(m):
    a=m.get('content') or []
    if isinstance(a,str):return a
    return '\n'.join(str(c.get('text') or '') for c in a if isinstance(c,dict) and c.get('type') in ('text','input_text','output_text','inputText'))
def parse(args):
    path,context,force=args;p=P(path);cod='.codex' in p.parts
    out=[];events=[];hits=collections.Counter();errors=[];cwd='';hh=hashlib.sha256()
    try:
        with p.open('rb') as f:
            stream=io.BufferedReader(zs.ZstdDecompressor().stream_reader(f),1048576) if p.suffix=='.zst' else f
            it=enumerate(stream,1)
            for no,l in it:
                if p.name.startswith('84fa82a5-') and no==97116:
                    l+=b''.join(x for _,x in itertools.islice(it,15));hits['joined']+=1
                hh.update(l)
                if cod and not any(k in l[:300] for k in (b'"message"',b'"session_meta"',b'"agent_message"',b'"user_message"')):
                    hits['other']+=1;continue
                try:v=j.loads(l)
                except Exception:
                    if not l.strip(b'\0 \r\n'):hits['null']+=1;continue
                    try:v=json.loads(l,strict=False);hits['repaired']+=1
                    except Exception:errors.append(no);continue
                if not isinstance(v,dict):continue
                m=v.get('payload') if cod else v.get('message')
                typ=v.get('type');ev=False
                if cod and typ=='session_meta':
                    cwd=(m or {}).get('cwd','');continue
                if not cod and not cwd:cwd=v.get('cwd','')
                if not isinstance(m,dict):continue
                if cod and typ=='event_msg' and m.get('type') in ('agent_message','user_message'):
                    ev=True;role='user' if m['type']=='user_message' else 'assistant';s=m.get('message','')
                elif (cod and typ=='response_item' and m.get('type')=='message') or (not cod and typ in ('user','assistant')):
                    role=m.get('role');s=content(m)
                else:hits['other']+=1;continue
                if role not in ('user','assistant') or not s or not isinstance(s,str):hits['nontext']+=1;continue
                text=clean(s)
                if not text:hits['service']+=1;continue
                label='event' if ev else ('summary' if v.get('isCompactSummary') or text.startswith('This session is being continued from a previous conversation') else 'turn')
                row=(no,v.get('timestamp'),role,text,sha(s.encode('utf8','replace')),label,str(v.get('uuid') or m.get('id') or '')+'|'+str(v.get('parentUuid') or ''))
                (events if ev else out).append(row)
        if events:
            avail=collections.Counter((r[2],r[3]) for r in out)
            for r in events:
                k=(r[2],r[3])
                if avail[k]:avail[k]-=1;hits['mirror']+=1
                else:out.append(r);hits['extra_event']+=1
            out.sort(key=lambda r:r[0])
        hits['turns']=len(out)
        ctx=bool(UM.search(str(p.parent)+' '+str(cwd))) or context
        match=ctx or any(UM.search(r[3]) for r in out)
        return path,hh.hexdigest(),hits,errors,ctx,match,out if match or force else []
    except Exception as e:return path,'',hits,[type(e).__name__],False,False,[]
def place(idx,kind,p,rows,ctx):
    # Direct, context carried between turns, and unresolved stretches stay separately addressable.
    flags=[(bool(UM.search(x[3])),bool(OTHER.search(x[3]))) for x in rows]
    other=any(b for a,b in flags)
    active=ctx or not other
    prev=[]
    for a,b in flags:
        if a or b:active=a
        prev.append(active)
    nxt=False
    for i in reversed(range(len(rows))):
        a,b=flags[i]
        if a or b:nxt=a
        prev[i]=prev[i] or nxt
    for i,(no,ts,role,s,h,label,uid) in enumerate(rows):
        a,b=flags[i]
        scope='ums' if (a or prev[i]) and not b else 'review'
        if label=='summary' or s.startswith(('<codex_delegation','<subagent','<agent_message','You are a code review','<instructions','[1] Retained source')):scope='review'
        idx.add(kind,p,s,scope,label+(':mixed' if b else ':direct' if a else ':context'),no,ts,role,h,uid)
def dbmeta():
    db=ro(HOME/'.codex/state_5.sqlite')
    parents={child:parent for parent,child in db.execute('select parent_thread_id,child_thread_id from thread_spawn_edges')}
    contexts={};guard=set()
    for id,cwd,title,prompt,origin,src,parent in db.execute('select id,cwd,title,first_user_message,git_origin_url,source,attached_thread_parent_id from threads'):
        if 'guardian' in src:guard.add(id)
        if parent:parents[id]=parent
        contexts[id]=bool(UM.search(' '.join(str(x or '') for x in (cwd,origin,title,prompt))))
    db.close()
    omit=OMIT|guard
    for _ in range(len(parents)+1):
        more={k for k,v in parents.items() if v in omit}-omit
        if not more:break
        omit.update(more)
    return parents,contexts,omit

def main():
    idx=Index('chats');parents,contexts,omit=dbmeta()
    paths=[p for root in [HOME/'.claude/projects',HOME/'.codex/sessions',HOME/'.codex/archived_sessions'] for p in root.rglob('*.jsonl*') if p.name.endswith(('.jsonl','.jsonl.zst','.jsonl.bak'))]
    related=set();pending=[];tot=collections.Counter()
    for p in paths:
        if sid(p) in omit:idx.inv(p,'guardian/self/excluded')
        else:pending.append((str(p),contexts.get(sid(p),False),False))
    def accept(result,link):
        path,h,hits,errors,ctx,match,rows=result
        if errors:idx.alert(path,'parse',errors)
        if not link:tot.update(hits)
        if rows:
            p=P(path)
            place(idx,'codex' if '.codex' in p.parts else 'claude',p,rows,ctx or link)
            related.add(sid(p))
        idx.inv(path,'linked' if link and rows else 'related' if rows else 'other' if not match else 'no turns',h,j.dumps(dict(hits)).decode())
    with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61)) as pool:
        for i,res in enumerate(pool.map(parse,pending,chunksize=3)):
            accept(res,False)
            if i%1000==0:idx.db.commit();print(i,len(related),flush=True)
        # Identify subagents and workflows using parent ID in path or recorded spawn edge.
        descendants=related.copy()
        for _ in range(len(parents)+1):
            a={k for k,v in parents.items() if v in descendants}-descendants
            if not a:break
            descendants.update(a)
        linked=[(a,False,True) for a,b,c in pending if sid(P(a)) in descendants and idx.db.execute('select verdict from inventory where path=?',(a,)).fetchone()[0]=='other']
        for res in pool.map(parse,linked,chunksize=3):accept(res,True)
    for child,parent in parents.items():
        if child in related:idx.db.execute("update evidence set meta=meta||? where path like ?",('|parent='+parent,'%'+child+'%'))
    report('chat-scan',dict(files=len(paths),totals=dict(tot),linked=len(linked)))
    idx.finish()
