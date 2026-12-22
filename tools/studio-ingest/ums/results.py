"""Independent reconciliation. A correct round trip never certifies input completeness."""
from verify import *
from files import EXT,ext,IGNORE
from lineage import ROOTS,LAB
from more import info
import concurrent.futures as cf,tarfile
def members(f):
    try:
        if f.suffix=='.zip':
            with zipfile.ZipFile(f) as z:return f,[x.filename for x in z.infolist() if not x.is_dir()],None
        with tarfile.open(f,'r|gz') as z:return f,[x.name for x in z if x.isfile()],None
    except Exception as e:return f,[],type(e).__name__
def stamp(pack):
    sizes=collections.Counter();failed=[]
    for p,verdict in pack:
        try:sizes[verdict]+=P(p).lstat().st_size
        except Exception as e:failed.append((p,type(e).__name__))
    return sizes,failed
def read_archives(root):
    got=[]
    for d,ds,fs in os.walk(root):
        ds[:]=[n for n in ds if n.lower() not in IGNORE and not (P(d)/n).is_symlink()]
        got.extend(P(d)/f for f in fs if f.lower().endswith(('.zip','.tar.gz')))
    return got
def main():
    d=connect('corpus')
    out={};issues=[];omissions=[]
    docs={};blob={}
    for path,verdict,h in d.execute('select path,verdict,checksum from inventory order by rowid'):
        docs[path]=verdict
        if h:blob[path]=h
    inventory=set(docs)
    recordpaths={p for p, in d.execute('select distinct path from records')}
    trees={}
    for item in ('worktrees','extra-trees','legacy-trees','related-trees','catalog-refs-trees'):
        trees.update(j.loads((OUT/(item+'.json')).read_bytes()))
    absences=[];counters={};conflicts=[];archives=set()
    additional=[M/'bulka',M/'_site-wt/bulka',M/'Foundation-Music-Lab',M/'studio-hub-client',T/'superpowers/bulka']
    folders=set([p for p,m in roots()]+[T/'superpowers/yue2-studio',T/'superpowers/cluster']+ROOTS+LAB+additional+[P(p) for p in trees])
    from music_sources import NOTES,LABS
    folders.update(NOTES+LABS)
    archives.update(P(x) for x in j.loads((OUT/'music-archives.json').read_bytes()))
    sizecounts=collections.Counter()
    excluded=[(p,v) for p,v in docs.items() if v in ('protected','non-text/extension','binary','log/generated','not-ums','other-code','empty','blank','no-text-layer','typed-history-only','private/system','guardian/self/excluded') and '!' not in p and '#' not in p]
    with cf.ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
        for raw,meta in pool.map(info,((P(p),'worktree') for p in trees)):
            p=P(raw)
            if 'error' in meta:
                issues.append([raw,'no-git-metadata',sum(1 for key in recordpaths if key.startswith(raw+'\\'))]);continue
            if meta['head']!=trees[raw].get('head'):issues.append([raw,'different HEAD'])
            c=collections.Counter()
            for name in meta['files']:
                path=str(p/name);v=docs.get(path,'missing')
                if path in recordpaths:c['represented']+=1
                else:
                    c[v]+=1
                    if v in ('missing','error','git-absent','text','report','structured','git:text'):absences.append(path)
                if name.lower().endswith(('.zip','.tar.gz')) and P(path).exists():archives.add(P(path))
            counters[raw]=dict(c)
        for group in pool.map(read_archives,folders):archives.update(group)
        archives.update((HOME/'.codex/visualizations').glob('2026/12/01/*/studio-handoff-20261202/yue2/worktrees/*.zip'))
        byarchive={}
        for f,names,err in pool.map(members,sorted(archives)):
            missing=[name for name in names if str(f)+'!'+name not in inventory and str(P(str(f)+'!'+name)) not in inventory]
            if missing or err:omissions.append((str(f),err,missing))
            byarchive[str(f)]=[len(names),len(missing),err]
        for sizes,err in pool.map(stamp,(excluded[i:i+256] for i in range(0,len(excluded),256))):
            sizecounts.update(sizes);conflicts.extend(err)
    report('archive-check',byarchive)
    report('source-check',dict(git=counters,missing_git=absences,archives=omissions,bytes_by_file_status=sizecounts,failed_stat=conflicts))
    out.update(git_trees=len(counters),git_problems=issues,git_paths=sum(sum(a.values()) for a in counters.values()),git_absent=len(absences),
               archive_files=len(byarchive),archive_entries=sum(x[0] for x in byarchive.values()),archives_incomplete=len(omissions),missing_members=sum(x[1] for x in byarchive.values()))
    def scalar(s):return d.execute(s).fetchone()[0]
    out['scope']=d.execute('select scope,count(*),sum(size),sum(stored) from documents group by 1').fetchall()
    out['interval_bytes']=scalar('select sum(stored) from documents')
    out['distinct_bytes']=scalar('select sum(size) from documents')
    out['occurrences']=scalar('select count(*) from records')
    out['distinct_texts']=scalar('select count(*) from documents')
    out['absent_body']=scalar('select count(*) from records left join documents using(digest) where documents.id is null')
    out['absent_message']=scalar('select count(*) from aligned a where not exists(select 1 from records r where r.digest=a.digest)')
    out['unbacked_entries']=scalar("""select count(*) from inventory i where verdict in ('text','report','structured','full-structure','file-history','git:text','archive-text') and not exists(select 1 from records r where r.path=i.path and r.raw=i.checksum)""")
    out['protected_as_content']=scalar("select count(*) from records where kind!='credential-ref' and (path like '%.env.docker' or path like '%\\\\.env' or path like '%\\\\local-server-api-key' or path like '%\\\\openrouter-api-key')")
    out['qa_projection_only']=scalar("select count(*) from records r where kind='qa-task' and not exists(select 1 from records a where a.kind='qa-source' and a.path=r.path)")
    out['uncommitted']=sum(len(x.get('dirty',[])) for x in trees.values())
    out['counts']=d.execute('select kind,count(*),count(distinct path),count(distinct digest) from records group by 1').fetchall()
    out['db_check']=scalar('pragma quick_check')
    out['stages']=d.execute('select check_name from verification').fetchall()
    out['status']='incomplete' if any((absences,issues,omissions,conflicts,out['absent_body'],out['absent_message'],out['unbacked_entries'],out['protected_as_content'],out['qa_projection_only'],out['db_check']!='ok')) else 'checked-files-only'
    out['verified']=0
    out['bytes_before_dedup']=scalar("select sum(size) from records join documents using(digest)")
    out['only_review']=scalar("select count(*) from (select digest from records group by digest having min(scope='review')=1)")
    out['pin_gaps']=scalar("select count(distinct i.path) from inventory i where i.verdict='no-blob' and not exists(select 1 from records r where r.path=i.path)")
    out['private_tables']=scalar("select count(*) from inventory where verdict='unmapped-table'")
    out['pin_unbacked']=scalar("select count(*) from inventory i where i.verdict='pin-text' and not exists(select 1 from records r where r.path=i.path and r.raw=i.checksum)")
    if out['pin_gaps'] or out['private_tables'] or out['pin_unbacked']:out['status']='incomplete'
    report('results',out)
    print({k:v for k,v in out.items() if k not in ('counts','scope','git_problems')},flush=True)
    rebuilt=verify_documents(d);out['verified']=len(rebuilt)
    assert out['verified']==out['distinct_texts']
    report('results',out)
    print('reconstructed:',out['verified'])
