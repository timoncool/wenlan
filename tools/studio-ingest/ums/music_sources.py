"""Additional primary libraries, research roots and history, kept separately by provenance."""
from lineage import *
import extra,check,lineage,fields,combine,archives
from chats import sid
from legacy_chats import MUSIC
from pins import DATA
MATCH=re.compile(UM.pattern+'|'+MUSIC.pattern,re.I)
ARCHIVE=HOME/'Downloads/yue2-music.zip'
LIBRARIES=[DATA/'library.sqlite',HOME/'AppData/Local/MiniMax Music3 Studio/library.sqlite']
PLAYLISTS={'songs','playlists','playlist_songs','music_jobs','score_results','album_order','checkpoint_listening_jobs','playlist_preferred_takes','legacy_ids','legacy_import_content','openrouter_paid_results'}
REFS=[p for p in (M/'_refs').iterdir() if re.search(r'(?i)music|song|ace-|mm3|yue|aiplay',p.name) and p.is_dir()]
ROOTS=[p for p in REFS if (p/'.git').exists()]+[T/'ACE-Music-Flash-Benchmark',T/'ProjectsTEMP_swarmFoundation-Music-Lab']
LABS=[p for p in REFS if p not in ROOTS]
NOTES=[P('D:/Projects/Music/Claude Music'),HOME/'Documents/bulka-docs',P('F:/AI/Bulka/app'),DATA.parent/'resources']+[d for d in DATA.iterdir() if d.is_dir() and d.name not in ('models','logs','webview-data')]
def init_music():
    extra.UM=check.UM=files.UM=MATCH
    files.EXT.update(('mdx','svg','svelte','astro','inc','mk','comp','inl','srt','glsl'))
def library(idx,p):
    assert not P(str(p)+'-wal').exists()
    db=sqlite3.connect(p.as_uri()+'?mode=ro&immutable=1',uri=True)
    db.row_factory=sqlite3.Row
    before=sha(p.read_bytes())
    assert db.execute('pragma quick_check').fetchone()[0]=='ok'
    for t, in db.execute("select name from sqlite_master where type='table'"):
        if t not in PLAYLISTS:
            idx.inv(str(p)+'#'+t,'log/generated' if t in ('journal','sqlite_sequence') else 'unmapped-table')
            continue
        total=0
        for n,row in enumerate(db.execute('select * from '+t)):
            obj=dict(row);counts=collections.Counter()
            for k,x in list(obj.items()):
                if k.endswith('_json') and isinstance(x,str):
                    try:obj[k]=j.loads(x)
                    except ValueError:pass
            s=j.dumps(fields.clean_json(obj,counts),option=j.OPT_SORT_KEYS).decode()
            idx.add('library-row',p,s,'review','personal-library',t+':'+str(obj.get('id',n)),obj.get('created_at') or obj.get('submitted_at'),raw=before,meta=t)
            total+=1
        idx.inv(str(p)+'#'+t,'library-table',before,total)
    db.close()
    assert sha(p.read_bytes())==before
    idx.inv(p,'music-library',before)
class Edits:
    def __init__(self):self.items=[];self.z=zs.ZstdCompressor(level=2)
    def add(self,k,p,s,scope,why,n,ts,meta):
        self.items.append((n,ts,meta,prepare(s,scope,why,'',self.z)))
def versions(p):
    out=Edits()
    check.previous(out,p)
    return p,extra.snapshots(p),out.items
def collect():
    idx=Index('music-local');init_music();db=connect('corpus')
    for p in LIBRARIES:
        if p.is_file():library(idx,p)
        else:idx.inv(p,'absent-root')
    todo={};zips={ARCHIVE}
    for p, in db.execute("select distinct path from inventory where verdict='non-text/extension' and path like '%.zip'"):
        if MATCH.search(p) and '!' not in p and not db.execute("select 1 from inventory where path like ? limit 1",(p+'!%',)).fetchone():zips.add(P(p))
    for root in NOTES:
        for p,mode in walk(root,'reference',idx):
            if p.suffix.lower() in ('.zip','.gz') and p.name.endswith(('.zip','.tar.gz')):zips.add(p)
            if not db.execute('select 1 from records where path=?',(str(p),)).fetchone():todo[str(p)]=mode
    for r in [HOME/'Downloads',HOME/'Documents',T,M/'_refs',DATA]:
        for p in r.iterdir():
            if p.is_file() and (MATCH.search(p.name) or p.name in ('studio-settings.json','studio-hub.json')) and not any(x in p.name.lower() for x in ('handoff-ums-corpus','transcript-knowledge','wenlan','swarmvault')):
                if not db.execute('select 1 from records where path=?',(str(p),)).fetchone():todo[str(p)]='reference'
    helper=Native();jobs=[(P(p),m) for p,m in todo.items()]
    paths=[p for p, in db.execute("select path from inventory where stage='rust' and path like '%.claude%jsonl'")]
    seen={(path,int(pos),meta,digest) for path,pos,meta,digest in db.execute("select path,pos,meta,digest from records where kind='edit-evidence'")}
    old={(norm(meta),path) for meta,path in db.execute("select meta,path from records where kind='historical-edit'")}
    refs=set();absent=set();bad=0
    with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61),initializer=init_music) as pool:
        for part in pool.map(batch,(jobs[i:i+32] for i in range(0,len(jobs),32))):write_batch(idx,part,todo,helper)
        for values in pool.map(inspect_archive,((str(p),'worktree') for p in zips)):
            for p,v,h,ts,b in values:
                idx.inv(p,v,h,ts)
                if v=='archive-error':idx.alert(p,v,ts)
                if b:idx.insert('archive-version',p,b,stamp=ts)
        report('music-archives',[str(p) for p in zips])
        print('libraries and loose files',len(jobs),len(zips),flush=True)
        for p,snaps,items in pool.map(versions,paths,chunksize=8):
            for n,ts,orig,b in items:
                if b and (p,n,orig,b[3]) not in seen:idx.insert('edit-evidence',p,b,n,ts,meta=orig)
            for orig,name,when in snaps:
                root=HOME/'.claude/file-history'/sid(P(p))
                if P(name).name!=name:bad+=1;continue
                f=root/name
                if (norm(orig),str(f)) in refs:continue
                refs.add((norm(orig),str(f)))
                if not f.is_file():absent.add((orig,str(f)));continue
                if (norm(orig),str(f)) in old:continue
                data=f.read_bytes();h=sha(data)
                if ext(P(orig)) not in EXT or b'\0' in data[:4096]:
                    idx.inv(f,'history-binary',h,orig);continue
                idx.inv(f,'file-history',h,orig)
                idx.add('historical-edit',f,data.decode('utf8','replace'),'review','same-session-backup',stamp=when,raw=h,meta=orig)
        for p, in db.execute("select distinct path from inventory where verdict='structured' and not exists(select 1 from records r where r.path=inventory.path and r.kind='archive-structure')"):
            if not P(p).is_file() or ext(P(p))!='json':continue
            _,_,h,kind,ts,b,counts=fields.field_doc((p,'structured',None))
            idx.inv(p,'full-structure',h,j.dumps(dict(counts)).decode())
            idx.insert(kind,p,b,stamp=ts)
    helper.close()
    report('music-versions',dict(session_files=len(paths),refs=len(refs),missing=sorted(absent),bad=bad))
    print('backup links',len(refs),'missing exact source',len(absent),'bad',bad,flush=True)
    idx.db.execute("update evidence set scope='review' where kind not in ('historical-edit','edit-evidence')")
    idx.finish()
def main():
    if not (OUT/'catalog-refs.sqlite').exists():lineage.main('catalog-refs',ROOTS,LABS)
    if not (OUT/'music-local.sqlite').exists():collect()
    combine.combine('music-sources',('catalog-refs','music-local'))
