from verify import *
from check import merge
def combine(stage,parts):
    if not (OUT/(stage+'.sqlite')).exists():
        idx=Index(stage)
        db=idx.db
        for part in parts:
            db.execute('attach database ? as src',((OUT/(part+'.sqlite')).as_uri()+'?mode=ro',))
            assert db.execute("select count(*) from src.sqlite_master where type='index' and name='dig'").fetchone()[0]
            db.execute('insert or ignore into bodies select * from src.bodies')
            db.execute('insert or replace into inventory select * from src.inventory')
            db.execute('insert into alerts select * from src.alerts')
            db.execute("""insert into evidence(kind,path,pos,stamp,actor,scope,reason,raw,digest,redactions,meta)
              select kind,path,pos,stamp,actor,scope,?||reason,raw,digest,redactions,meta from src.evidence""",(part+':',))
            db.commit();db.execute('detach database src')
        db.execute("update evidence set scope='review' where kind='legacy-chat' and reason like '%:completed' and scope!='review'")
        idx.finish()
    assert connect(stage).execute("select 1 from sqlite_master where name='dig'").fetchone()
    merge(stage)
def main():
    combine('music-evidence',('lineage','music-history','related'))
