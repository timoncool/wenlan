from pathlib import Path
import re,json
d=Path(__file__).parent
def read(n):return [json.loads(l) for l in (d/(n+'.log')).read_text('utf-8-sig').splitlines() if l.startswith('{')]
rules=r"""0[.,]2;ровно|равен|равн|границ;не (счит|помеч|буд|подпад|выстав|отмеч|возник|срабат|став|явля|устан|попад)|false
fp32;ручн
4|четыр;общ|все|суммар
muscriptor;audio\.cpp
60;default_block
minisign;tauri.conf|обнов
webview2;bootstrap|бутстр|загрузчик
speaker_turns;sample|отсч;частот|sample_rate
токен|token;seed
отдель|разн;процесс
кэш|кеш|переиспольз;состояни|state
48;моно|mono;ffmpeg
сервер;крипто|osrng|crypto
speech;parakeet
припев;untitled
lrc;врем|тайм|синхр
чекпоинт|контрольн|снимок;перед|до кажд
опрос|полл|poll|опраш|провер;повтор|занов|не отправл
song_create;mcp
engines_list;speak_text
10;удар|бараб|перкус
ins;vocal;пауз|тишин
off|конец|заверш|оконч;дорож|трек
vst;процесс
cloudflare;studio-hub
studios.json;верси;запуск
имени|назван;размер;neighbor
ace-train;hot-step;music
demucs;roformer
json;bpm;swing
gemma;ruaccent
09.10|9 октября;30
4.2.2;dub;27
7|семь
613;предупреж|warning""".splitlines()
def match(x):return all(re.search(r,x['answer'].lower()) for r in rules[int(x['id'][1:])-1].split(';'))
for p in ['fact','pair']:
 a,b=[read(p+i) for i in '34']
 assert len(a)==len(b) and all((x['id'],x.get('size'),x['tokens'])==(y['id'],y.get('size'),y['tokens']) for x,y in zip(a,b))
 for i in range(0,len(a),35):
  for y in (a,b):
   z=y[i:i+35];print(p,i,sum(map(match,z)),[x['id'] for x in z if not match(x)])
  for x,y in zip(a[i:i+35],b[i:i+35]):
   if match(x)!=match(y):print(x['id'],(y if match(x) else x)['answer'][:270])
