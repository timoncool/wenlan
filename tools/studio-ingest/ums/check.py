from files import *
from chats import sid
from verify import connect,verify_documents,materialize
def previous(idx,path):
    # File history links may have expired. Use only structured version evidence,
    # never execution output or tool invocation text as a document.
    path=P(path)
    with path.open('rb') as f:
        for no,line in enumerate(f,1):
            if b'"toolUseResult"' not in line or not (b'"originalFile"' in line or b'"filePath"' in line):continue
            try:m=j.loads(line)
            except Exception:continue
            r=m.get('toolUseResult')
            if not isinstance(r,dict):continue
            origin=r.get('filePath')
            if not origin or not UM.search(origin) or PRIVATE.search(norm(origin)) or EXCLUDE.search(norm(origin)):continue
            if ext(P(origin)) not in EXT:continue
            for label in ['originalFile','content']:
                text=r.get(label)
                if not isinstance(text,str) or not text.strip():continue
                idx.add('edit-evidence',path,text,'review',label,no,m.get('timestamp'),meta=origin)
def git_blobs(repo,objects):
    """Stream and validate local blobs. No fetching, checkout or writes in the source repo."""
    proc=subprocess.Popen(['git','--no-optional-locks','-C',repo,'cat-file','--batch'],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env={**os.environ,'GIT_NO_LAZY_FETCH':'1','GIT_ALLOW_PROTOCOL':'file','GIT_TERMINAL_PROMPT':'0'})
    try:
        for key in objects:
            proc.stdin.write(key+b'\n');proc.stdin.flush()
            metadata=proc.stdout.readline().split()
            if len(metadata)!=3:
                yield None
                continue
            assert metadata[:2]==[key,b'blob']
            b=proc.stdout.read(int(metadata[-1]));assert proc.stdout.read(1)==b'\n'
            assert hashlib.sha1(b'blob '+str(len(b)).encode()+b'\0'+b).hexdigest()==key.decode()
            yield b
    finally:
        proc.stdin.close();proc.stdout.close()
        assert proc.wait()==0

def sparse(idx,repos=None,missing=None):
    if repos is None:
        db=connect('extra');repos=j.loads((OUT/'worktrees.json').read_bytes())
        missing=[P(p) for p, in db.execute("select path from inventory where verdict='git-absent'")]
    for repo,meta in repos.items():
        p=P(repo);files=[x for x in missing if x.is_relative_to(p)]
        if not files:continue
        head=meta['head']
        data=git(p,'ls-tree','-r','-z',head)
        tree={}
        for item in data.split(b'\0'):
            if item:
                pre,f=item.split(b'\t',1)
                tree[p/f.decode('utf8','replace')]=pre.split()[-1]
        for x in files:
            if x not in tree:idx.alert(x,'not-in-tree')
        selected=[x for x in files if x in tree]
        for x,b in zip(selected,git_blobs(repo,(tree[x] for x in selected)),strict=True):
            if b is None:idx.alert(x,'not-in-odb');continue
            key=tree[x]
            status='binary/asset'
            if ext(x) in EXT and not PRIVATE.search(norm(x)) and not EXCLUDE.search(norm(x)):
                status,r=extract(x,'worktree',b)
                if status=='text':
                    kind,s,scope=r
                    idx.add(kind,x,s,scope,'git-blob',head,raw=sha(b),meta=key.decode())
                elif status=='structured':
                    for kind,s,scope,role,num,ts,who,meta2 in r:idx.add(kind,x,s,scope,role,num,ts,who,sha(b),meta2)
            idx.inv(x,'git:'+status,sha(b),head+':'+key.decode())
def workflows(p):
    try:v=j.loads(p.read_bytes())
    except Exception:return
    if not isinstance(v,dict) or not UM.search(j.dumps(v).decode()):return
    keep={k:v[k] for k in ('title','customTitle','description','workflowPhase','result','summary','worktreeBranch','worktreePath','script','scriptPath') if k in v}
    if keep:return (p,j.dumps(keep,option=j.OPT_INDENT_2).decode(),v.get('timestamp'))
def gather_extras():
    idx=Index('supplement')
    sparse(idx)
    c=connect('extra')
    ids={P(p).parent.name for p, in c.execute("select path from inventory where verdict='history-missing'")}
    for root in [HOME/'.claude/projects']:
        for p in root.rglob('*.jsonl'):
            if p.stem in ids:previous(idx,p)
        with cf.ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
            for found in pool.map(workflows,root.rglob('*.json')):
                if found:
                    p,s,ts=found
                    idx.inv(p,'workflow',sha(p.read_bytes()))
                    idx.add('workflow',p,s,'review','session-metadata',stamp=ts)
    for p in [HOME/'.codex/AGENTS.md',HOME/'.claude/CLAUDE.md']:
        if not p.is_file():continue
        # only sections applicable to the project; unrelated global instructions do not belong here
        text=p.read_text('utf-8-sig')
        for n,s in enumerate(re.split(r'(?m)(?=^## )',text)):
            if 'корпус UMS' not in s and (UM.search(s) or 'studio-iteration' in s):
                idx.add('rules',p,s,'shared','section',n,utc(p.stat().st_mtime))
    idx.finish()
def merge(stage='supplement'):
    # One local transaction. Retain the original extraction manifest for provenance.
    db=sqlite3.connect(OUT/'corpus.sqlite',uri=True)
    db.executescript("pragma temp_store=memory; pragma cache_size=-524288;pragma synchronous=normal;")
    if db.execute("select count(*) from records where stage=?",(stage,)).fetchone()[0]:return
    db.execute('attach database ? as src',((OUT/(stage+'.sqlite')).as_uri()+'?mode=ro',))
    db.execute("insert into records select null,?,* from src.evidence",(stage,))
    db.execute("insert into inventory select ?,* from src.inventory",(stage,))
    db.execute("insert into issues select ?,* from src.alerts",(stage,))
    if stage=='fields':
        db.execute("insert into credential_refs select * from src.credential_refs")
        db.execute("update records set scope='review',reason=reason||':projection-only' where kind='qa-task' and path in(select path from src.evidence)")
    docs=verify_documents(db)
    old=len(docs)
    d=zs.ZstdDecompressor();enc=zs.ZstdCompressor(level=2)
    new=db.execute('select b.digest,b.body,min(e.scope) from src.bodies b join src.evidence e using(digest) where not exists(select 1 from documents a where a.digest=b.digest) group by b.digest').fetchall()
    docs.extend(d.decompress(b) for _,b,_ in new)
    import struct
    from audit import EXE
    proc=subprocess.Popen([str(EXE)],stdout=subprocess.PIPE,stdin=subprocess.PIPE)
    for b in docs:
        proc.stdin.write(struct.pack('<BI',0,len(b)));proc.stdin.write(b)
    proc.stdin.close()
    for i,line in enumerate(proc.stdout):
        if i<old:continue
        p=0;pieces=[]
        for a,b,t in j.loads(line):
            if i==a and p==b:pieces.append(docs[i][b:t])
            p+=t-b
        raw=b''.join(pieces)
        h,_,scope=new[i-old]
        assert sha(docs[i])==h and p==len(docs[i])
        db.execute('insert into documents values(?,?,?,?,?,?,?)',(i,h,scope,p,len(raw),line,enc.compress(raw)))
    assert proc.wait()==0 and i+1==len(docs)
    del docs
    assert len(verify_documents(db))==old+len(new)
    assert db.execute('select count(*) from records left join documents using(digest) where documents.id is null').fetchone()[0]==0
    db.execute("insert into verification values(?,'verified')",(stage,))
    db.commit();db.close()
def main():
    if not (OUT/'supplement.sqlite').exists():gather_extras()
    merge()
