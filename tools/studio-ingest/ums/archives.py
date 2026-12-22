from files import *
from check import merge
from verify import connect
import tarfile,io
def inspect_archive(item):
    archive,mode=item;out=[];enc=zs.ZstdCompressor(level=2)
    def handle(z):
        for entry in z.infolist():
            if entry.is_dir():continue
            key=entry.filename
            run(key,z,entry,entry.date_time)
    def run(key,z,entry,when):
        p=P(key);e=ext(p);origin=archive+'!'+key
        def note(reason,h='',record=None):out.append((origin,reason,h,str(when),record))
        if '__MACOSX' in p.parts or p.name.startswith('._'):return note('apple-metadata')
        if e in ('log','jsonl') or EXCLUDE.search(norm(p)):return note('technical')
        if PRIVATE.search(norm(p)) and not name_is_source(p):return note('protected')
        if e not in EXT|{'zip','svg','abc','patch','inc','flag'} and p.name!='LICENSE':return note('nontext')
        b=z.read(entry) if isinstance(z,zipfile.ZipFile) else z.extractfile(entry).read()
        h=sha(b)
        if e=='zip':
            note('archive',h)
            with zipfile.ZipFile(io.BytesIO(b)) as sub:
                for member in sub.infolist():
                    if member.is_dir():continue
                    run(key+'!'+member.filename,sub,member,member.date_time)
            return
        global_rule='studio-rules-originals.zip' in archive and re.search(r'(?i)^sources/(?:superpowers cluster|global instructions|rules|Claude memory|skills|agent definitions)/',key)
        if mode=='cluster' and not global_rule and not UM.search(key) and not UM.search(b.decode('utf8','ignore')):return note('other',h)
        if e=='pdf':
            import pymupdf
            with pymupdf.open(stream=b,filetype='pdf') as pdf:s='\n'.join(page.get_text() for page in pdf)
        elif b'\0' in b[:8192]:return note('nontext',h)
        else:s=b.decode('utf-8-sig','replace')
        if not s.strip():return note('empty',h)
        scope='shared' if global_rule else 'ums' if ('sources/superpowers yue2-studio/' in key or key.startswith('sources/yue2-studio')) else 'reference'
        if mode=='research' or ('sources/superpowers art-studio/' in key):scope='review'
        if 'openai codex v' in s.lower() and 'workdir: ' in s and 'session id: ' in s:
            tool=Native();s=tool.call(canon(s).encode(),1).decode();tool.close()
        note('archive-text',h,prepare(s,scope,'archived-version',h,enc))
    try:
        if archive.lower().endswith('.zip'):
            with zipfile.ZipFile(archive) as z:handle(z)
        else:
            with tarfile.open(archive,'r|gz') as z:
                for member in z:
                    if member.isfile():run(member.name,z,member,utc(member.mtime))
    except Exception as e:out.append((archive,'archive-error','',type(e).__name__,None))
    return out
def main():
    stage='archives'
    if not (OUT/'archives.sqlite').exists():
        idx=Index(stage);src=connect('files')
        candidates=list(src.execute("""select path,detail from inventory where verdict='non-text/extension' and (path like '%.zip' or path like '%.tar.gz') and detail in ('worktree','research','cluster','current')"""))
        stats=collections.Counter()
        with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61)) as pool:
            for members in pool.map(inspect_archive,candidates):
                for p,why,h,ts,doc in members:
                    stats[why]+=1;idx.inv(p,why,h,ts)
                    if why=='archive-error':idx.alert(p,why,ts)
                    if doc:idx.insert('archive-version',p,doc,stamp=ts)
        idx.finish()
        print(len(candidates),dict(stats),flush=True)
    merge(stage)
