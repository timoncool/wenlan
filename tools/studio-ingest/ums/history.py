from chats import *
def exports(idx):
    for p in (HOME/'Downloads/claude-export').glob('*.zip'):
        if not p.name.startswith(('conversations','projects','memories')):continue
        with zipfile.ZipFile(p) as z:
            for i in z.infolist():
                ref=str(p)+'!'+i.filename
                raw=z.read(i);idx.inv(ref,'export',sha(raw))
                data=j.loads(raw);del raw
                if p.name.startswith('conversations'):
                    for a in data:
                        rows=[]
                        for no,m in enumerate(a.get('chat_messages') or [],1):
                            text=m.get('text') or ''
                            blocks=content(m)
                            if blocks and blocks not in text:
                                text=blocks if text in blocks else text+'\n'+blocks
                            s=clean(text)
                            if s:rows.append((no,m.get('created_at'),'user' if m.get('sender')=='human' else m.get('sender'),s,sha(text.encode()),'turn',str(m.get('uuid'))+'|'+str(m.get('parent_message_uuid'))))
                        hit=bool(UM.search(a.get('name') or ''))
                        sub=ref+'#'+a['uuid']
                        if hit or any(UM.search(r[3]) for r in rows):
                            place(idx,'claude-export',sub,rows,hit)
                            idx.inv(sub,'related',d=len(rows))
                        else:idx.inv(sub,'other',d=len(rows))
                elif p.name.startswith('projects'):
                    ctx=bool(UM.search(data.get('name') or ''))
                    for m in [data]+data.get('docs',[]):
                        text='\n'.join(filter(None,(m.get(k) for k in ['name','description','prompt_template','filename','content'])))
                        if ctx or UM.search(text):idx.add('claude-project',ref,text,'review' if OTHER.search(text) else 'ums','export',m['uuid'],m.get('created_at'))
                else:
                    for k,v in list(data.get('project_memories',{}).items())+[('main',data.get('conversations_memory'))]+[(x['path'],x.get('content')) for x in data.get('memory_files',[])]:
                        if not v:continue
                        s=v if isinstance(v,str) else j.dumps(v).decode()
                        if UM.search(s):idx.add('claude-memory',ref,s,'review' if OTHER.search(s) else 'ums','export',k)
                del data
def main():
    idx=Index('history')
    c=ro(OUT/'chats.sqlite')
    parents,ctx,omit=dbmeta()
    known=collections.defaultdict(set);allids=set()
    for p,h in c.execute("select path,raw from evidence where kind='codex'"):known[sid(P(p))].add(h)
    for p,h in c.execute("select path,digest from evidence where kind='codex'"):known[sid(P(p))].add(h)
    hashes=set();pairs=set();claude=set()
    for p,h in c.execute('select path,checksum from inventory'):
        if '.codex' in p:allids.add(sid(P(p)))
        else:hashes.add(h);pairs.add(norm(p));claude.add(sid(P(p)))
    manifest=HOME/'.codex/memory/claude-import/all-claude-sessions.jsonl'
    missing=set();stats=collections.Counter()
    for l in manifest.open('rb'):
        v=j.loads(l);p=P(v['source_path']);h=v['sha256'].lower()
        if h in hashes:stats['sha_present']+=1
        elif norm(p) in pairs:stats['changed']+=1
        else:
            stats['absent']+=1;missing.add(sid(p))
            idx.inv(p,'old-unmatched',h,sid(p))
    stats.update(dict(missing_parent=len(missing),other_copy_parent=len(missing&claude)))
    print(dict(stats),flush=True)
    hist=HOME/'.codex/thread_history_1.sqlite'
    db=ro(hist)
    sql="select thread_id,rollout_ordinal,item_json,created_at_ms,turn_id from thread_items where item_type in ('userMessage','agentMessage')"
    by=collections.defaultdict(list)
    for id,num,js,t,turn in db.execute(sql):
        if id in omit:continue
        m=j.loads(js);user=m['type']=='userMessage'
        raw=content(m) if user else m.get('text') or ''
        s=clean(raw)
        if not s:continue
        by[id].append((num,utc(t/1000) if t else '','user' if user else 'assistant',s,sha(raw.encode()),'projection',str(m.get('id'))+'|'+turn))
    db.close()
    for id,rows in by.items():
        path=str(hist)+'#'+id
        if not (id in known or ctx.get(id) or any(UM.search(r[3]) for r in rows)):continue
        rows.sort(key=lambda x:x[0])
        mask=[r[4] not in known[id] and sha(MASK.sub('[REDACTED]',r[3]).encode()) not in known[id] for r in rows]
        idx.inv(path,'projection',d=f'{sum(mask)}/{len(rows)}')
        if any(mask):
            place(idx,'codex-projection',path,rows,ctx.get(id,False))
            idx.db.executemany('delete from evidence where path=? and pos=?',[(path,str(r[0])) for r,b in zip(rows,mask) if not b])
    for id,hit in ctx.items():
        if hit and id not in omit and id not in allids:
            stats['ums_no_jsonl']+=1
            idx.inv(id,'no-rollout' if id not in by else 'sql-only')
    stats['visible_ids']=len(allids);stats['state_non_guardian']=len(set(ctx)-omit)
    report('registry',dict(stats))
    idx.db.commit()
    exports(idx)
    idx.db.execute('delete from bodies where digest not in (select digest from evidence)')
    idx.finish()
