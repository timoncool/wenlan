from files import *
from chats import UUID,sid
from more import info,log
import concurrent.futures as cf
def snapshots(path):
    out=set()
    with P(path).open('rb') as f:
        for l in f:
            if b'"file-history-snapshot"' not in l[:160]:continue
            try:v=j.loads(l)
            except Exception:continue
            for key,rec in (v.get('snapshot',{}).get('trackedFileBackups') or {}).items():
                if not rec or not rec.get('backupFileName'):continue
                orig=P(rec.get('realParentDir') or P(key).parent)/P(key).name
                if UM.search(str(orig)+' '+key) and not PRIVATE.search(norm(orig)):
                    out.add((str(orig),rec['backupFileName'],rec.get('backupTime') or ''))
    return out
def extra_sources(idx):
    root=HOME/'.claude/file-history'
    parentids={p.name for p in root.iterdir()}
    c=ro(OUT/'chats.sqlite')
    paths=[p for p, in c.execute("select path from inventory where path like '%.claude%'") if sid(P(p)) in parentids]
    history={p.name:p for p in root.glob('*/*') if p.is_file()}
    seen=set()
    with cf.ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
        for path,versions in zip(paths,pool.map(snapshots,paths)):
            for orig,name,when in versions:
                q=root/sid(P(path))/name
                if not q.exists():q=history.get(name,q)
                if (orig,str(q)) in seen:continue
                seen.add((orig,str(q)))
                if not q.exists():idx.inv(q,'history-missing',d=orig);continue
                data=q.read_bytes();h=sha(data)
                if ext(P(orig)) not in EXT or b'\0' in data[:4096]:idx.inv(q,'history-binary',h,orig);continue
                s=data.decode('utf8','replace')
                idx.inv(q,'file-history',h,orig)
                idx.add('historical-edit',q,s,'review','file-history',stamp=when,raw=h,meta=orig)
    desk=HOME/'AppData/Roaming/Claude/claude-code-sessions'
    ids={sid(P(p)) for p, in c.execute('select path from inventory')}
    for p in desk.rglob('*.json'):
        try:v=j.loads(p.read_bytes())
        except Exception:idx.alert(p,'desktop-format');continue
        if not isinstance(v,dict):continue
        if UM.search(' '.join(str(v.get(k) or '') for k in ('title','cwd','originCwd'))):
            id=v.get('cliSessionId')
            idx.inv(p,'desktop-match' if id in ids else 'desktop-unresolved',d=id)
def registry(idx,todo):
    idx.db.execute('create table credential_refs(name text, source text, line int, origin text)')
    key=re.compile(r'\b[A-Z][A-Z_0-9]*(?:_API_KEY|_TOKEN|_SECRET|_PASSWORD|_PRIVATE_KEY)\b|(?<=secrets\.)[A-Z][A-Z_0-9]+|openrouter-api-key|local-server-api-key')
    for p in todo:
        if ext(p) not in EXT or (PRIVATE.search(norm(p)) and not name_is_source(p)):continue
        if ext(p) not in ('rs','ts','tsx','md','yaml','yml','example','toml','py','ps1','sh','js','mjs'):continue
        for i,line in enumerate(p.read_text('utf-8',errors='ignore').splitlines(),1):
            for token in set(key.findall(line)):
                idx.db.execute('insert into credential_refs values(?,?,?,?)',(token,str(p),i,'reference'))
    for name in ('openrouter-api-key','local-server-api-key'):
        p=P('F:/AI/YuE2 Studio/data')/name
        idx.db.execute('insert into credential_refs values(?,?,?,?)',(name,str(p),None,'present' if p.is_file() else 'not-at-installed-data-path'))
    for n,path,line,origin in idx.db.execute('select * from credential_refs'):
        idx.add('credential-ref',path,n,'shared',origin,line)
def main():
    idx=Index('extra');helper=Native()
    c=ro(OUT/'files.sqlite')
    repo=j.loads((OUT/'worktrees.json').read_bytes())
    todo={};trees={}
    for p in list(P('C:/').iterdir())+list((M/'_site-wt').iterdir()):
        if not UM.search(p.name):continue
        if p.is_file():todo[p]='worktree';continue
        if p.name=='yue2-e0-target':idx.inv(p,'generated/link-dir');continue
        if (p/'.git').exists():
            d,meta=info((p,'worktree'));trees[d]=meta
            if 'error' in meta:idx.alert(d,'git_metadata')
            elif meta['common'] not in {x.get('common') for x in repo.values()}:
                _,records,tags=log(d)
                if not records:idx.alert(d,'git_history')
                for rec in (records or b'').split(b'\0'):
                    if not rec.strip():continue
                    commit,ts,author,parent,s=rec.strip(b'\n').decode('utf8','replace').split('\x1f',4)
                    idx.add('git-linked',d,s,'linked','commit',commit,ts,author,meta=parent)
        todo.update(walk(p,'worktree',idx))
    report('extra-trees',trees)
    for p,v,m in c.execute("select path,verdict,detail from inventory where verdict in ('protected','non-text/extension')"):
        p=P(p)
        if v=='protected' and name_is_source(p):todo[p]=m
        if m in ('current','worktree','component','research') and ext(p) in ('svg','comp','vert','frag','prior','old','metal','gradle','srt','vtt','mdown','text','pyi','tf','rkt','proto','dox','shader','tpp','glsl','ipp','hip','inc','mak','cu','psm1','json5','gd','rmd','rsh','pl','tmpl','cuh','cl','clh','bzl','def','d.ts','sln','vcxproj','csproj','conf','kt','bas','s','inl','mdx','bak','sql','props','mk','tsv','env.example'):todo[p]=m
    for root in [HOME/'.claude/scheduled-tasks',M/'.serena',T/'.serena',T/'studio-hub',T/'UMS-Handoff',P('F:/AI/YuE2 Studio/data/component-channel')]:
        for p,mode in walk(root,'search',idx):
            if ext(p) in DOC and not c.execute('select 1 from inventory where path=?',(str(p),)).fetchone():todo[p]=mode
    for path,meta in {**repo,**trees}.items():
        for f in meta.get('files',[]):
            p=P(path)/f
            if p in todo or c.execute('select 1 from inventory where path=?',(str(p),)).fetchone():continue
            if not p.exists():idx.inv(p,'git-absent');continue
            todo[p]=meta['mode']
    with cf.ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
        for row in pool.map(scan,todo.items()):
            p=P(row[0]);mode=todo[p]
            if row[1]=='non-text/extension' and ext(p) in ('comp','svg','prior','old','srt','vtt','pyi','inc','tpp','ipp','def','s','inl','mk','sln','vcxproj','csproj','bak','tmpl','pl','bzl','shader','gd','props','mak','clh','tf','dox','rmd','text'):
                b=p.read_bytes();status,s=extract(p,mode,b)
                row=(str(p),status,sha(b),utc(p.stat().st_mtime),s)
                if status=='text' and ext(p) in ('svg','bak','old','prior'):s=(s[0],s[1],'reference');row=(*row[:4],s)
            save(idx,row,helper,mode)
    helper.close()
    registry(idx,[PRIMARY/f for f in repo[str(PRIMARY)]['files']])
    extra_sources(idx);idx.finish()
