import re
rules=[
('ONNX Runtime: установка и загрузка',r'onnxruntime|onnx runtime|onnx.?рантайм'),
('MIDI и гармония',r'\bmidi\b|миди|chords? track|дорожк\w* аккорд'),
('Обучение адаптеров',r'(?:train|обуч|тренир).{0,30}(?:lora|адаптер|лора)|(?:lora|лора|адаптер).{0,30}(?:train|обуч|тренир)'),
('Адаптеры LoRA',r'lora|локр|lokr|лор[ауые]\b'),
('Запуск движка',r'engine.{0,35}(start|launch)|(?:start|launch).{0,25}engine|движок.{0,24}запуст|запускается движок'),
('Каверы',r'cover mode|кавер|cover song|翻唱'),
('Разделение и инструментал',r'\bstems?\b|\b(?:source|vocal|track|music|audio) separation\b|инструментал|instrumental|разделен\w* (?:трек|голос|дорож|вокал|музык)|отделен\w* вокал'),
('Ноты и партитура',r'\babc\b|sheet music|партитур|score editor'),
('Ударения и произношение',r'ударени|произнош|pronunciation|accent|омограф'),
('Голоса и клоны',r'клонир|voice|голос|speak|озвуч|qwen.?tts'),
('Субтитры и перевод',r'субтитр|subtit|перевод|translat|captions'),
('Видеопамять и GPU',r'cuda|\bgpu\b|vram|vulkan|out of memory|видеокарт|видеопамят|\bamd\b|\brtx\b|\bmps\b|graphics cards?'),
('Управление через агентов',r'\bmcp\b|агент\w*|\bagents?\b'),
('Стили и жанры',r'\b(?:styles?|genres?)\b|стил[ьяею]|жанр'),
('Установка и обновление',r'update|install|установ|обнов|установ|portable|обновл|installer|установк'),
('Загрузка моделей',r'download|скача|загруз|huggingface'),
('Экспорт и импорт',r'export|import|экспорт|импорт|ffmpeg'),
('Сбой запуска приложения',r'crash|запуска|вылет|открыва|launch|won.t start|start up'),
('Интерфейс',r'интерфейс|interface|button|кнопк|\b(?:web)?ui\b|settings|настройк|display|\bwindow\b'),
('Генерация',r'генерац|генерир|generat|song|песн|music|музык'),
('Запросы возможностей',r'feature|добав|просьб|пожелани|предложен|support for')]

def subject(text):
    text=re.sub(r'(?s)\x60\x60\x60.*?\x60\x60\x60',' ',text)
    text=re.sub(r'(?i)https?://\S+',' ',text)
    text=re.sub(r'(?i)!\[.*?\]\(.*?\)',' ',text)
    lines=[]
    env=False
    for line in text.splitlines():
        if re.match(r'^#{2,6}\s',line):
            env=bool(re.search(r'(?i)\b(system|version|graphics card|operating system|logs?|hardware|gpu|os|environment|версия|система|видеокарта|логи)\b',line))
            continue
        if not env and not line.lstrip().startswith(('>','- [','_No response_')):
            lines.append(line)
    return ' '.join(lines).strip()

def classify(card):
    title=re.sub(r'(?i)^\s*\[(?:bug|feature|enhancement|question)\]\s*','',card['title'])
    for field in (title,subject(card['text'])[:420]):
        for label,pattern in rules:
            if re.search(pattern,field,re.I):return label
    return 'Другие темы'

if __name__=='__main__':
    def probe(t,b=''):
        return classify(dict(title=t,text=b))
    assert probe('System error on Windows')=='Другие темы'
    assert probe('Problem','### System / Система\nWindows\n### Graphics card\nRTX 4090')=='Другие темы'
    assert probe('Problem','### System\nWindows\n### What happened?\nНужны субтитры')=='Субтитры и перевод'
    assert probe('Style selector fails','Sounds like random MIDI')=='Стили и жанры'
    assert probe('Export stems')=='Разделение и инструментал'
    assert probe('Import MIDI file')=='MIDI и гармония'
