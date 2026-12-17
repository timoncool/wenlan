import json,statistics
from pathlib import Path as P
d=P(__file__).parent
def read(n):return [json.loads(l) for l in (d/(n+'.log')).read_text('utf8').splitlines() if l.startswith('{')]
a,v,t=map(read,['bundle','wikibench','typedbench'])
assert (len(a),len(v),len(t))==(54,30,75)
lines=['# Seppia · Qwen4 IQ4_XS · 4090 · Wenlan','',
'Локальные измерения 16 декабря. Hybrid DFlash2, LoRA 0,55, KV FP8, embed-host, vision off, ctx 262144 (динамическое выделение). Giga выключен. Повторное использование префикса не запрещалось. Все времена — сумма HTTP-запросов, включая чтение и генерацию; каждый режим решал одни и те же задачи.','',
'## Одинаковый объём — десять полных исходников, короткий ответ на вопрос по каждому файлу',
'Три порядка файлов. Режим off. Медиана суммарного времени по трём прогонам, не время одного запроса.']
for n in [1,2,5,10]:
 z=[x for x in a if x['n']==n]
 lines.append(f"- По {n} файлов: медиана входа {statistics.median(x['tokens'] for x in z):.0f} токенов; {statistics.median(sum(x['seconds'] for x in z if x['j']==j) for j in range(3)):.2f} с за весь комплект.")
lines+=['','## Режимы','На шести страницах (3 материала × 2 прогона) проверяется автоматическое совпадение всех цитат, не истинность. Лимит 3200 токенов на ответ, одна попытка. Отдельно 5 задач × 3 прогона, 21 поле за цикл, JSON Schema задаёт типы и ключи, но не ответы. Лимит 2200 токенов. Формат метрики: поля, запросы без ошибок, время всех 15 запросов.']
for mode in ('legacy','off','low','high','xhigh'):
 z=[x for x in v if x['mode']==mode];y=[x for x in t if x['mode']==mode]
 lines.append(f"- {'extract' if mode=='legacy' else mode}: страницы {sum(x['valid'] for x in z)}/6, обрывов {sum(x['finish']=='length' for x in z)}, {sum(x['seconds'] for x in z):.2f} с. Поля {sum(x['n']-len(x['wrong']) for x in y)}/63; без ошибок {sum(not x['wrong'] for x in y)}/15, {sum(x['seconds'] for x in y):.2f} с.")
lines+=['','extract — без reasoning, T 0,1 / top_p 0,95. off — без reasoning, 0,7 / 0,8. Остальные — с reasoning, 1,0 / 0,95. Top_k 20. В обработчике Seppia нет presence_penalty, поэтому off — приближение к рекомендации Qwen. У off обнаружена инверсия неравенства в Speech при наличии верной цитаты.','',
'Тесты не доказывают оптимальность на всём архиве. Сырые результаты: bundle.log, wikibench.log, typedbench.log. Черновые efforts.log и fair.log не используются в итогах: не везде давали достаточную выдержку и теряли ответы под другими именами полей.']
(d/'SE PPIA.md'.replace(' ','')).write_text('\n'.join(lines),'utf8')
print('\n'.join(lines[-8:-3]))
