from support import *
import concurrent.futures as cf
def info(pair):
    p,mode=pair
    try:
        common=git(p,'rev-parse','--path-format=absolute','--git-common-dir').strip().decode()
        head=git(p,'rev-parse','HEAD').strip().decode()
        files=git(p,'ls-files','-z').decode('utf8','replace').split('\0')
        dirty=git(p,'status','--porcelain=v1','-z','--untracked-files=all').decode('utf8','replace').split('\0')
        return str(p),dict(common=common,head=head,files=[f for f in files if f],dirty=[f for f in dirty if f],mode=mode)
    except Exception as e:return str(p),dict(error=type(e).__name__)
def log(d):
    try:
        records=git(d,'log','--all','--no-show-signature','--format=%H%x1f%aI%x1f%an%x1f%P%x1f%B%x00')
        tags=git(d,'for-each-ref','--format=%(refname:short)%1f%(objectname)%1f%(*objectname)%1f%(creatordate:iso-strict)%1f%(contents)%00','refs/tags')
        return d,records,tags
    except Exception:return d,None,None
def main():
    idx=Index('more')
    candidates=[(p,mode) for p,mode in roots() if (p/'.git').exists() and mode!='reference']
    with cf.ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
        repos=dict(pool.map(info,candidates))
        report('worktrees',repos)
        groups={}
        for d,v in sorted(repos.items(),key=lambda kv:kv[0]!=str(PRIMARY)):
            if 'error' in v:idx.alert(d,'git_metadata');continue
            groups.setdefault(v['common'],d)
        for d,records,tags in pool.map(log,groups.values()):
            if records is None:idx.alert(d,'git_history');continue
            category='git-primary' if d==str(PRIMARY) else 'git-linked'
            idx.inv(d,category,repos[d]['head'])
            for record in records.split(b'\0'):
                if not record.strip():continue
                commit,when,actor,parents,s=record.strip(b'\n').decode('utf8','replace').split('\x1f',4)
                idx.add(category,d,s,'ums' if d==str(PRIMARY) else 'linked','commit',commit,when,actor,meta=parents)
            for rec in tags.split(b'\0'):
                if not rec.strip():continue
                name,ref,peeled,stamp,s=rec.strip(b'\n').decode('utf8','replace').split('\x1f',4)
                idx.add('tag',d,name+'\n'+s,'ums' if d==str(PRIMARY) else 'linked','release',name,stamp,meta=peeled or ref)
    idx.finish()
