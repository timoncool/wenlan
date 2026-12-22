from files import *
from verify import connect
from more import info,log
from check import sparse
from archives import inspect_archive
import files
ACE=r'(?<![a-z])(?:ace[-_ .]?(?:step|music|flash|studio|cpp)|acestep|acpp[-_ ]|hot[-_ ]step|эйс[- ]?(?:степ|студи)|эйсстеп)'
MM=r'(?<![a-z])(?:mini[-_ ]?max|мм3\b|mm3(?![a-z0-9])|мини[- ]?макс)'
LEG=re.compile(ACE+'|'+MM,re.I)
ROOTS=[M/k for k in ('ACE-Step-Studio','ACE-Step-cpp-Studio','MiniMax-Music3-Studio','mm3-37-pin-legacy-gpu','ACE-Step-Studio-pinokio','_site-wt/ACE-Step-cpp-Studio','_site-wt/MiniMax-Music3-Studio')]
LAB=[T/'superpowers'/k for k in ('ace-step-studio','ace-studio','minimax-studio')]+[HOME/'Downloads/ACE-Step-Studio-3.0-post']
def init():
    files.UM=LEG
    files.EXT.update(('svg','comp','abc','inc','inl','mk','nsh','srt','clh','glsl'))
def main(stage='lineage',roots=ROOTS,lab=LAB):
    idx=Index(stage);modes={};helper=Native()
    init()
    with cf.ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
        meta=dict(pool.map(info,[(p,'worktree') for p in roots]))
        report('legacy-trees' if stage=='lineage' else stage+'-trees',meta)
        groups={}
        for path,m in meta.items():
            if 'error' in m:idx.alert(path,'legacy-git');continue
            groups.setdefault(m['common'],path)
        for path,records,tags in pool.map(log,groups.values()):
            if not records:idx.alert(path,'legacy-log');continue
            idx.inv(path,'legacy-git',meta[path]['head'])
            for r in records.split(b'\0'):
                if not r.strip():continue
                oid,ts,who,parent,s=r.strip(b'\n').decode('utf8','replace').split('\x1f',4)
                idx.add('legacy-commit',path,s or oid,'linked','commit',oid,ts,who,meta=parent)
            for r in tags.split(b'\0'):
                if not r.strip():continue
                tag,oid,peeled,ts,s=r.strip(b'\n').decode('utf8','replace').split('\x1f',4)
                idx.add('legacy-tag',path,tag+'\n'+s,'linked','release',tag,ts,meta=peeled or oid)
    for root in roots+lab:
        for p,mode in walk(root,'worktree' if root in roots else 'research',idx):modes[str(p)]=mode
    missing=[]
    for root,m in meta.items():
        for f in m.get('files',[]):
            p=P(root)/f
            if p.is_file():modes[str(p)]='worktree'
            else:missing.append(p)
    sparse(idx,meta,missing)
    db=connect('files')
    for p,why in (() if stage=='catalog-refs' else db.execute("select path,verdict from inventory where verdict in ('not-ums','other-code','self-review','protected')")):
        if stage!='lineage' and not re.search(r'(?i)bulka|foundation[-_ ]music|studio-hub-client',p):continue
        path=P(p)
        if any(x in norm(path) for x in OMIT) or ext(path)=='jsonl' or not path.is_file():continue
        if (ext(path) in DOC or LEG.search(p) or ext(path) in ('json','toml','yaml','yml')) and not (PRIVATE.search(norm(p)) and not name_is_source(path)):
            modes.setdefault(p,'search')
    jobs=[(P(p),m) for p,m in modes.items()]
    archives=[(p,m) for p,m in modes.items() if m!='search' and p.lower().endswith(('.zip','.tar.gz'))]
    with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61),initializer=init) as pool:
        for i,pack in enumerate(pool.map(batch,(jobs[n:n+32] for n in range(0,len(jobs),32)))):
            write_batch(idx,pack,modes,helper)
            if not i%500:idx.db.commit()
        for members in pool.map(inspect_archive,archives):
            for p,why,h,stamp,body in members:
                idx.inv(p,why,h,stamp)
                if why=='archive-error':idx.alert(p,why,stamp)
                if body:idx.insert('archive-version',p,body,stamp=stamp)
    helper.close()
    idx.db.execute("update evidence set scope='linked' where scope in ('current','ums','shared') and reason not like 'search%'")
    idx.db.execute("update evidence set scope='review' where reason like 'search%'")
    if stage=='catalog-refs':
        idx.db.execute("update evidence set scope='reference' where scope!='review'")
    print('legacy files',len(jobs),len(archives),len(missing),flush=True);idx.finish()
