from audit import EXE
from support import *
import time,struct
STAGES=['chats','rust','history','more','files','extra']
SCOPE=['current','ums','shared','linked','reference','review']
def connect(stage):return ro(OUT/(stage+'.sqlite'))
def schema(db):
    db.executescript("""
    pragma temp_store=memory;pragma cache_size=-524288;pragma synchronous=normal;
    create table records(id integer primary key,stage text,sid int,kind text,path text,pos text,stamp text,actor text,scope text,reason text,raw text,digest text,redactions int,meta text);
    create table inventory(stage text,path text,verdict text,checksum text,detail text);
    create table issues(stage text,path text,reason text,detail text);
    create table documents(id integer primary key,digest text unique,scope text,size integer,stored int,recipe blob,payload blob);
    create table verification(check_name text, value text);
    """)
def assemble(db):
    for stage in STAGES:
        db.execute('attach database ? as source',((OUT/(stage+'.sqlite')).as_uri()+'?mode=ro',))
        db.execute('insert into records select ?,?,* from source.evidence',(None,stage))
        db.execute('insert into inventory select ?,* from source.inventory',(stage,))
        db.execute('insert into issues select ?,* from source.alerts',(stage,))
        if stage=='extra':db.execute('create table credential_refs as select * from source.credential_refs')
        if stage=='rust':db.execute('create table aligned as select * from source.aligned')
        db.commit();db.execute('detach database source')
    db.executescript('''
      create index source_paths on records(path);
      create index hashes on records(digest);
      create index status on inventory(stage,path);
      create index rust_idx on aligned(path,pos);
      create index rust_dig on aligned(digest,path);
      update records set scope='review',reason=reason||':parent-only' where stage='chats' and path in (select path from inventory where stage='chats' and verdict='linked');
      update records set scope='review',reason=reason||':noncanonical' where stage='chats' and kind='claude' and not exists (select 1 from aligned a where a.path=records.path and a.pos=cast(records.pos as integer));
      update records set reason=reason||':projection-mirror',scope='review' where kind='codex-projection' and exists(select 1 from aligned a where a.path like '%'||substr(records.path,-36)||'%' and a.digest=records.digest);
      update records set scope='reference',reason=reason||':built' where (path like '%\\assets\\%-________.js' or path like '%\\assets\\%-________.css' or path like '%\\web-61\\assets\\%' or path like '%\\node_modules\\%') and scope!='review';
      update records set scope='review',reason=reason||':sensitive' where redactions>0 and scope not in ('review','reference');
      create view canonical as select r.* from records r where scope in ('ums','current','shared');
      create view needs_review as select * from records where scope='review';
    ''')
    # No contents copied from the storage project, control answers, or the active thread.
    for term in OMIT:
        assert db.execute('select count(*) from records where path like ?',('%'+term+'%',)).fetchone()[0]==0
    db.commit()
def verify_documents(db):
    z=zs.ZstdDecompressor();docs=[];total=0
    for i,h,n,stored,recipe,payload in db.execute('select id,digest,size,stored,recipe,payload from documents order by id'):
        assert i==len(docs)
        b=z.decompress(payload);assert len(b)==stored
        local=bytearray();p=0
        for d,a,t in j.loads(recipe):
            k=t-a
            assert k>0 and 0<=d<=i
            if d==i and a==len(local):local.extend(b[p:p+k]);p+=k
            elif d==i:
                assert t<=len(local)
                local.extend(local[a:t])
            else:local.extend(docs[d][a:t])
        assert p==stored and len(local)==n and sha(local)==h,(i,h,n,stored,len(local),p)
        docs.append(bytes(local));total+=n
    return docs
def materialize(db):
    priority={};loc={}
    for stage in STAGES:
        for h in connect(stage).execute('select digest from bodies'):loc[h[0]]=stage
    for h,scope in db.execute('select digest,scope from records'):
        priority[h]=min(priority.get(h,100),SCOPE.index(scope))
    order=sorted(priority,key=lambda h:(priority[h],loc[h],h))
    print('canonical documents',len(order),flush=True)
    src={s:connect(s) for s in STAGES}
    proc=subprocess.Popen([str(EXE)],stdin=subprocess.PIPE,stdout=subprocess.PIPE)
    z=zs.ZstdDecompressor();enc=zs.ZstdCompressor(level=2)
    original=[]
    for h in order:
        payload=src[loc[h]].execute('select body from bodies where digest=?',(h,)).fetchone()[0]
        b=z.decompress(payload);assert sha(b)==h
        original.append(b)
        proc.stdin.write(struct.pack('<BI',0,len(b)));proc.stdin.write(b)
    proc.stdin.close()
    print('submitted',sum(map(len,original)),flush=True)
    shared=0;written=0;total=0
    for i,line in enumerate(proc.stdout):
        doc=original[i];fragments=[];p=0
        for d,a,b in j.loads(line):
            if i==d and a==p:fragments.append(doc[a:b])
            else:shared+=1
            p+=b-a
        content=b''.join(fragments)
        h=order[i];assert p==len(doc)
        db.execute('insert into documents values(?,?,?,?,?,?,?)',(i,h,SCOPE[priority[h]],p,len(content),line,enc.compress(content)))
        written+=len(content);total+=1
    assert proc.wait()==0 and total==len(order)
    print('stored',written,shared,flush=True)
    db.commit()
    for c in src.values():c.close()
    return shared
def main():
    start=time.time()
    target=OUT/'corpus.sqlite'
    if target.exists():raise FileExistsError(target)
    db=sqlite3.connect(target,uri=True)
    schema(db);assemble(db);print('manifest',round(time.time()-start,2),flush=True)
    shared=materialize(db)
    full=verify_documents(db)
    assert db.execute('select count(*) from records left join documents using(digest) where documents.id is null').fetchone()[0]==0
    assert db.execute('pragma quick_check').fetchone()==('ok',)
    summary=dict(verified=len(full),references=shared,records=db.execute('select count(*) from records').fetchone()[0],
                 occurrence_bytes=db.execute('select sum(size) from records join documents using(digest)').fetchone()[0],
                 distinct_bytes=sum(map(len,full)),unique_range_bytes=db.execute('select sum(stored) from documents').fetchone()[0],
                 by_first_scope=db.execute('select scope,count(*),sum(size),sum(stored) from documents group by scope').fetchall(),
                 alerts=db.execute('select reason,count(*) from issues group by 1').fetchall(),seconds=round(time.time()-start,2))
    report('totals',summary);print(summary)
    db.execute('insert into verification values(?,?)',('roundtrip',j.dumps(summary).decode()))
    db.commit();db.close()
