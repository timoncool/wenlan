from pathlib import Path
import json, statistics
d=Path(__file__).parent
def read(name):
 f=d/(name+".log")
 if not f.is_file():return []
 return [json.loads(line) for line in f.read_text('utf-8-sig').splitlines() if line.startswith('{')]
v,t,a=map(read,['retest','retest_fields','retest_bundle'])
print(len(v),len(t),len(a))
lines=['# Повторное измерение Seppia для Wenlan — 16 декабря 2026',
'',
'IQ4_XS, LoRA 0,55, Hybrid DFlash2, KV FP8, RTX 4090, локальная генерация. Нет max_tokens/max_completion_tokens, нет тайм-аута на чтение. Физический предел — остаток контекста 262 144. Все результаты ниже — новые запросы, не экстраполяция обрезанных ответов. Реальное время от отправки до готового ответа, включая префилл.','']
for title,rows in zip(('Вики','Поля','Контекст'),(v,t,a)):
 if not rows:continue
 lines.append(f"{title}: {sum(x['finish']=='stop' for x in rows)} из {len(rows)} ответов завершены с finish_reason=stop, максимум {max(x['out'] for x in rows)} выходных токенов.")
lines+=['','## Сравнение','Два прогона: история обращений, Speech и Dub. Страница засчитана по формату, если ответ закончен и все цитаты найдены дословно и однозначно; это не доказательство правильности вывода. Отдельный тест: пять задач по три раза, 21 поле за цикл, JSON Schema задаёт имена и типы, но не ответы.','']
for mode in ('legacy','off','low','high','xhigh'):
 z=[x for x in v if x['mode']==mode];y=[x for x in t if x['mode']==mode]
 if not z:continue
 line=f"- {'extract' if mode=='legacy' else mode}: цитаты {sum(x['valid'] and x['finish']=='stop' for x in z)}/{len(z)} страниц, {sum(x['seconds'] for x in z):.2f} с; ответов длиннее 3200 токенов: {sum(x['out']>3200 for x in z)}."
 if y:line+=f" Верных полей {sum(x['n']-len(x['wrong']) for x in y)}/{sum(x['n'] for x in y)}, целиком правильных ответов {sum(not x['wrong'] for x in y)}/{len(y)}, {sum(x['seconds'] for x in y):.2f} с."
 print(line);lines.append(line)
lines+=['','Профили: extract — reasoning отключён, T 0,1 / top_p 0,95. off — отключён, 0,7 / 0,80. low, high и xhigh — 1,0 / 0,95. Везде top_k 20. Presence penalty обработчик не читает. Различия отражают профили в целом, не только усилие рассуждений.','','## Одинаковая работа с разным размером входа','Полные 10 исходников, короткие ответы, профиль off, 3 порядка файлов. Медиана времени за комплект, не за запрос.']
if len(a)==54:
 for n in (1,2,5,10):
  z=[x for x in a if x['n']==n]
  lines.append(f"- По {n} файлов: {statistics.median(x['tokens'] for x in z):.0f} токенов на входе (медиана); {statistics.median(sum(x['seconds'] for x in z if x['j']==j) for j in range(3)):.2f} с на комплект.")
if (len(v),len(t),len(a))==(30,75,54):
 assert len({(r['mode'],r['i'],r['j']) for r in v})==30
 assert len({(r['mode'],r['i'],r['j']) for r in t})==75
 assert all(sorted(i for r in a if r['j']==j and r['n']==n for i in r['group'])==list(range(10)) for n in (1,2,5,10) for j in range(3))
 lines+=['','## Контроль смысла','Speech, stress.rs:208: условие scored.len() > 1 && p - second < DOUBT_MARGIN. На первом проходе off неверно описал знак сравнения, хотя цитата константы 0,2 была точной. В первом проходе extract и low верно назвали критерий. Для Dub проверка по higgs.rs:59–72: 10 символов на русском дают 158 кадров; ровно на границе 5,0 с срабатывания нет.','',
 'Повторения одного материала не являются независимыми задачами. Это пилот, не доказательство превосходства на всём архиве. Сырые журналы: retest.log, retest_fields.log, retest_bundle.log.']
 (d/'SEPPIA.md').write_text('\n'.join(lines)+'\n','utf8')
