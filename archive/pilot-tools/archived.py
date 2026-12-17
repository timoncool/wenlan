from verify_v3 import *
import statistics
c=sqlite3.connect(dbpath.as_uri()+'?mode=rw',uri=True,timeout=5)
sql="SELECT supersedes FROM memories WHERE supersedes IS NOT NULL AND pending_revision = 0 AND source = 'memory' AND supersede_mode = 'archive'"
def sample():
 print(c.execute("EXPLAIN QUERY PLAN "+sql).fetchall(),flush=True)
 times=[]
 for _ in range(3):
  t=time.perf_counter();res=c.execute(sql).fetchall();times.append(round((time.perf_counter()-t)*1000,3))
 print('n',len(res),times,flush=True)
 return sorted(res),statistics.median(times)
old,t=sample()
c.execute('BEGIN IMMEDIATE')
c.execute("CREATE INDEX IF NOT EXISTS wenlan_live_archive_v1 ON memories(source,space,supersedes) WHERE source='memory' AND pending_revision=0 AND supersede_mode='archive' AND supersedes IS NOT NULL")
new,v=sample()
if new==old and v<t:c.commit();print('OK')
else:c.rollback();print('reverted')
c.close()
