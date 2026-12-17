from pathlib import Path as P
import os,time,collections,json
tot=collections.Counter();large=[];skips=[];cats=collections.Counter()
def walk(p):
 total=0
 try:
  with os.scandir(p) as it:
   for f in it:
    try:
     info=f.stat(follow_symlinks=False)
     if info.st_file_attributes & 1024:continue
     if f.is_dir(follow_symlinks=False):
      size=walk(f.path);total+=size
      if size>200_000_000 or p=='F:\\':tot[f.path]=size
      if f.name.lower() in ('target','node_modules','.cache','__pycache__','tmp','temp','cache','pip-cache','debug','build','incremental','.pytest_cache','.venv','downloads','cache_data','crashdumps','logs') and size>100_000_000:cats[f.path]=size
     else:
      total+=info.st_size
      if info.st_size>=500_000_000 or (info.st_size>80_000_000 and f.name.lower().endswith(('.tmp','.log','.part','.dmp','.incomplete','.zip','.7z','.bak','.old','.etl','.tar.gz','.crdownload'))):large.append((info.st_size,f.path,info.st_mtime))
    except OSError:pass
 except OSError:skips.append(str(p))
 return total
walk('F:\\')
P('kb-audit-1216/space.json').write_text(json.dumps([tot,large,skips,cats],ensure_ascii=False),'utf8')
print([(k,round(n/1e9,1))for k,n in tot.most_common() if len(P(k).parts)<4][:27]);print(cats.most_common(15))
