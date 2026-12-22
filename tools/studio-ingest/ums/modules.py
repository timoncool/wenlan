"""Follow locally available submodules; never substitute a same-named file without checking its Git object."""
from pins import *
import hashlib
def source(p):
    try:
        b=P(p).read_bytes()
        for t in (b,b.replace(b'\r\n',b'\n')):
            key=hashlib.sha1(b'blob '+str(len(t)).encode()+b'\0'+t).hexdigest()
            if key in WANTED:return key,p,t
    except OSError:pass
WANTED=set()
def recover(idx,db,roots,pool):
    missing={p:h for p,h in db.execute("select path,detail from inventory where stage='pins' and verdict='no-blob'")}
    WANTED.update(missing.values())
    names={P(p.split('!')[-1]).name for p in missing}
    paths={p for p, in db.execute('select distinct path from inventory') if '!' not in p and p.rsplit('\\',1)[-1] in names and not PRIVATE.search(norm(p))}
    found={a[0]:a[1:] for a in pool.map(source,sorted(paths)) if a}
    def repo_candidates(root):
        ret={}
        keys=sorted(WANTED-set(found))
        for k,b in zip(keys,git_blobs(str(root),(x.encode() for x in keys)),strict=True):
            if b is not None:ret[k]=(str(root),b)
        return ret
    for hits in list(pool.map(repo_candidates,sorted(roots))):found.update(hits)
    for path,h in missing.items():
        if h not in found:continue
        orig,b=found[h];raw=sha(b)
        if b'\0' in b[:8192]:idx.inv(path,'git:binary',raw,h);continue
        idx.inv(path,'pin-text',raw,h)
        idx.add('pinned-source',path,b.decode('utf8','strict'),'reference','blob-recovered',path.split('@')[-1].split('!')[0],raw=raw,meta=orig+'@'+h)
    report('git-recovery',dict(paths_checked=len(paths),repos=len(roots),exact=len(found),not_found=[p for p,h in missing.items() if h not in found]))
    print('found',len(found),'of',len(missing),flush=True)
def build():
    db=connect('corpus');ix=Index('modules')
    trees={}
    for x in ('worktrees','extra-trees','related-trees','legacy-trees','catalog-refs-trees'):
        trees.update(j.loads((OUT/(x+'.json')).read_bytes()))
    roots={P(v['common']).parent for v in trees.values() if v.get('common')}
    todo=list(db.execute("select path,detail from inventory where stage='pins' and verdict='submodule'"))
    seen=set();links=[];projects={}
    def present(args):
        repo,oid=args
        try:return git(repo,'rev-parse','--verify',oid+'^{commit}').strip()==oid.encode()
        except subprocess.CalledProcessError:return False
    with cf.ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
        recover(ix,db,roots,pool)
        while todo:
            batchset=set()
            for parent,oid in todo:
                rel=parent.split('!')[-1]
                local=P(parent.split('@')[0])/rel
                options=[f for f in [local]+[P(d)/rel for d in trees] if (f/'.git').exists()]
                options=list(dict.fromkeys(options))
                ok=[x for x,v in zip(options,pool.map(present,[(r,oid) for r in options])) if v]
                links.append(dict(parent=parent,oid=oid,local=str(ok[0]) if ok else None))
                if not ok or oid in seen:continue
                seen.add(oid);repo=ok[0]
                batchset.add((repo.name,oid,str(repo)))
            todo=[]
            with cf.ProcessPoolExecutor(max_workers=max(1,min(os.cpu_count() or 1,len(batchset)))) as procs:
                for (name,rev,repo),rows in zip(batchset,procs.map(tree,batchset)):
                    for p,v,h,oid,b in rows:
                        ix.inv(p,v,h,oid)
                        if v=='submodule':todo.append((p,oid))
                        if b:ix.insert('module-source',p,b,rev,meta=name+':'+oid)
                        if v=='no-blob':ix.alert(p,v)
                    projects[rev]=dict(tag=name,entries=len(rows),missing=sum(v[1]=='no-blob' for v in rows))
    report('modules',dict(links=links,trees=projects))
    ix.finish()
def main():
    if not (OUT/'modules.sqlite').exists():build()
    assert connect('modules').execute("select 1 from sqlite_master where name='dig'").fetchone()
    merge('modules')
