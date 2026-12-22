from verify import *
from files import EXT,ext
import concurrent.futures as cf
def validate(row):
    path,raw,expected=row
    p=P(path)
    if not p.exists():return path,'absent'
    if not raw:return path,'inventory-only'
    try:d=p.read_bytes()
    except OSError:return path,'read-error'
    if sha(d)!=raw:return path,'changed'
    if not expected:return path,'hash-only'
    try:s=canon(d.decode('utf-8-sig'))
    except UnicodeError:return path,'other-encoding'
    return path,'exact' if sha(MASK.sub('[REDACTED]',s).encode()) in expected else 'transformed'
def main():
    db=ro(OUT/'corpus.sqlite')
    files={};stages={};tree=j.loads((OUT/'worktrees.json').read_bytes());tree.update(j.loads((OUT/'extra-trees.json').read_bytes()))
    for p,v,h in db.execute("select path,verdict,checksum from inventory where stage in ('files','extra','supplement') order by rowid"):
        files[p]=(v,h)
    bypath=collections.defaultdict(set)
    for p,h in db.execute("select path,digest from records where stage in ('files','extra','supplement')"):bypath[p].add(h)
    source_recheck=[]
    for p,(v,h) in files.items():
        if v not in ('text','report','structured','file-history') or '!' in p:continue
        source_recheck.append((p,h,bypath[p] if v=='text' else None))
    primary=collections.Counter();tracked=collections.Counter();gaps=[];flagged=[]
    for p,x in tree.items():
        for name in x.get('files',[]):
            f=str(P(p)/name);v=files.get(f,('not-listed',''))[0]
            tracked[v]+=1
            if p==str(PRIMARY):primary[v]+=1
            if v in ('not-listed','git-absent','error') or v in ('text','structured','report','git:text') and not bypath[f]:gaps.append(f)
    n=os.cpu_count();clock=time.time()
    with cf.ProcessPoolExecutor(max_workers=min(n,61)) as pool:
        checked=collections.Counter()
        for p,s in pool.map(validate,source_recheck,chunksize=64):
            checked[s]+=1
            if s not in ('exact','hash-only'):flagged.append([p,s])
    print(n,dict(checked),round(time.time()-clock,2),flush=True)
    out=dict(workers=n,checks=checked,primary=primary,tracked=tracked,unaccounted=gaps,recheck_flags=flagged)
    docs=verify_documents(db)
    out.update(records=db.execute('select count(*) from records').fetchone()[0],verified=len(docs),
        full_bytes=db.execute('select sum(size) from records join documents using(digest)').fetchone()[0],
        distinct_bytes=sum(map(len,docs)),unique_range_bytes=db.execute('select sum(stored) from documents').fetchone()[0],
        scopes=db.execute('select scope,count(*),sum(size),sum(stored) from documents group by 1').fetchall(),
        unresolved_references=db.execute('select count(*) from records left join documents using(digest) where documents.id is null').fetchone()[0],
        integrity=db.execute('pragma quick_check').fetchone()[0])
    checks=collections.Counter();evidence=collections.defaultdict(set)
    for kind,pos,path,i,scope in db.execute("""select kind,pos,path,d.id,r.scope from records r join documents d using(digest)
        where kind in ('issue','pr','comment','git-primary','tag','rules','review-report') or path like '%\\yue2-1220\\%'"""):
        b=docs[i];t=b.decode().lower()
        if kind in ('issue','pr','comment') and pos in ('651','685','721') and scope=='ums':
            evidence[kind+pos].add(i)
            if re.search(r'midi|chord|аккорд|bass|басов|миди',t):checks[kind+pos+':music']+=1
        if kind=='git-primary' and pos.startswith(('593aeae9','7cf352b6')):checks[pos[:8]]+=1
        if kind=='tag' and pos in ('v6.0.0','v6.1.0'):checks[pos]+=1
        if kind=='review-report':
            checks['roles_clean']+=int(not re.search(r'(?m)^(?:exec|thinking|tokens used|OpenAI Codex v.*)$',t))
        if str(PRIMARY).lower() in path.lower() and kind!='credential-ref':
            for name,rx in [('holdout',r'holdout'),('lm_dit',r'\blm\b[\s\S]*\bdit\b|\bdit\b[\s\S]*\blm\b'),('resume_optimizer',r'(?:resume|возобновл)[\s\S]*(?:optimizer|оптимизатор)|(?:optimizer|оптимизатор)[\s\S]*(?:resume|возобновл)'),('midi_bass',r'(?:midi|миди)[\s\S]*(?:bass|бас)')]:
                if re.search(rx,t):checks[name]+=1
        if kind=='rules' and P(path).name.lower() in ('contract.md','studio-iteration.md','codex-system.md','skill.md') and ('studio-iteration' in norm(path) or 'cluster' in norm(path) or P(path).name.lower()=='contract.md'):checks[P(path).name.lower()]+=1
    out.update(control=checks,issues={k:len(v) for k,v in evidence.items()})
    histories=collections.defaultdict(list)
    for p,d in db.execute("select path,detail from inventory where verdict='history-missing'"):histories[d].append(p)
    alternate=collections.Counter(norm(p) for p, in db.execute("select distinct meta from records where kind='edit-evidence'"))
    missing=[{'original':p,'references':v,'current':P(p).exists(),'historical_evidence':bool(alternate[norm(p)])} for p,v in histories.items()]
    report('missing-versions',missing)
    out['history']=dict(files=len(missing),versions=sum(len(m['references']) for m in missing),current=sum(m['current'] for m in missing),other_evidence=sum(m['historical_evidence'] for m in missing))
    report('coverage',out)
    print({k:v if k not in ('unaccounted','recheck_flags') else len(v) for k,v in out.items()},flush=True)
