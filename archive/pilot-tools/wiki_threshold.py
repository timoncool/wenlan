from wiki_test import *
assert P(api('GET','/health')['data_root'])==root
copy=repo/rel
assert copy.read_bytes()==source.read_bytes()
lines=copy.read_text('utf8').splitlines()
ln=next(i+1 for i,v in enumerate(lines) if 'const DOUBT_MARGIN:' in v)
basis=[dict(repo_root=str(repo),path=rel,line_start=ln,line_end=ln)]
r=api('POST','/pages',dict(title='Контроль изменения порога DOUBT_MARGIN',content='Для функции decide_sentence константа DOUBT_MARGIN определяет минимальный отрыв уверенного прогноза от второго варианта. Проверять только объявление константы.',code_basis=basis))
uri='/pages/'+r['id']
def state():
 api('POST','/pages/code-basis/recheck',{})
 got=api('GET',uri)['code_basis']
 print([(v['line_start'],v['state']) for v in got],flush=True)
 return got[0]['state']
try:
 assert state()=='ok'
 copy.write_text('// extra line\n'+source.read_text('utf8'),'utf8')
 assert state()=='moved'
 copy.write_text('// extra line\n'+source.read_text('utf8').replace('DOUBT_MARGIN: f32 = 0.2;', 'DOUBT_MARGIN: f32 = 0.45;'),'utf8')
 assert state()=='pending'
finally:
 shutil.copyfile(source,copy)
 state()
