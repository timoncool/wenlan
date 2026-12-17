"""Local evaluator only. No inputs from this file go to extraction or answering."""
from pathlib import Path
import hashlib, json
home=Path("F:/AI/Wenlan")
source=home/"studios/knowledge-v3"
repos=Path("music-studios")
test=home/"audit/studio-test"
extra=[]
def ref(f,needle):
    raw=f.read_bytes()
    line=next(i for i,l in enumerate(raw.decode().splitlines(),1) if needle.casefold() in l.casefold())
    return dict(path=str(f.resolve()),sha=hashlib.sha256(raw).hexdigest(),line=line,anchor=needle)
def question(idx,criteria,*refs):
    name=f"X{idx:02}"
    row=json.loads((test/"baseline-v4"/(name+".json")).read_bytes())
    assert row["id"]==name and refs
    extra.append(dict(id=name,query=row["query"],criteria=criteria,refs=refs))
design=source/"memory/2026-04-10-ace-step-studio-design.md-a8182f0fd531-0001.md"
question(1,["Русская локализация","bf16-модель marcorez8 как вариант","Портативная сборка Windows"],*[ref(design,k) for k in ("русский язык","marcorez8","install.bat")])
question(2,["Настройки → Модели","Там управление загрузкой и удалением дополнительных пакетов"],ref(source/"releases/ACE-Step-Studio-000db2d04099-0001.md","Settings - Models"))
script=source/"skills/acpp-linux-release.sh-595d35d34de4-0001.md"
question(3,["cpu, cuda, cuda12, vulkan","В чистой Ubuntu проверяется ldd на not found, libvulkan отдельно исключена; проверка --version"],ref(script,"cpu cuda cuda12 vulkan"),ref(script,"ldd /t"))
question(4,["YuE2 Studio 1.1.1; сохраняется состояние страницы Создать при переходе между вкладками"],ref(source/"issues/YuE2-Studio-1-0001.md","Исправлено в [1.1.1]"))
question(5,["Tauri не откладывают; оболочка нужна сразу","Вместо базовых команд MCP — полноценное управление"],ref(source/"codex/00000000-0000-0000-0000-000000000000-0001.md","В моём первом ТЗ были две ошибки"),ref(source/"pixoo/01-Plan.md-9e180394e1b6-0001.md","полноценный локальный MCP"))
midi=[ref(source/"issues/YuE2-Studio-651-0001.md","MIDI editor rejects"),ref(source/"pull-requests/YuE2-Studio-685-0001.md","Fixes #651"),ref(source/"releases/YuE2-Studio-90b1a0ceaf3c-0001.md","pull request #685"),ref(source/"issues/YuE2-Studio-721-0001.md","still rejects")]
question(6,["Обращение #651 в YuE2","PR #685 про удвоенный бас и релиз 6.0.0","Повторная жалоба #721, не доказательство регрессии"],*midi)
question(7,["Speech Studio уже принимает EPUB/FB2 и обрабатывает главы","Есть отдельные голоса персонажей и M4B","Отличить проверку распределения ролей и возможную дополнительную автоматизацию от уже реализованного"],ref(repos/"speech-studio/README.md","characters with their own voices"),ref(repos/"speech-studio/README.md","cast by the director"))
mirrors=[ref(p,"This patch switches those downloads") for p in sorted((source/"releases").glob("*.md")) if "This patch switches those downloads" in p.read_text("utf8")]
assert len(mirrors)==5
question(8,["Недоступны upstream URL релизов Microsoft, 404 при загрузке ONNX Runtime","Использовать версию с зеркалом студии и повторить загрузку","Не удалять существующие модели и исправный runtime","Не приписывать всем одну версию; версии для ACE-Step 4.0.2, MiniMax 4.0.3, YuE2 4.1.1, Dub 4.6.1, Speech 0.5.1 примеры, не обязательный перечень"],*mirrors)
question(9,["Dungeon Ultimate, локальный Parakeet TDT","Моно WAV 16 кГц, отправка на /api/asr или инструмент asr_transcribe","Отделить распознавание речи от логики команд в новой игре"],ref(repos/"dungeon-ultimate/README_RU.md","Parakeet-TDT"),ref(repos/"dungeon-ultimate/frontend/src/App.tsx","16 kHz mono WAV"),ref(repos/"dungeon-ultimate/crates/du-server/src/mcp.rs","asr_transcribe"))
question(10,["YuE2: готовые караоке-тайминги LRC → экспорт SRT","VideoSOS: вертикальный формат 9:16 и субтитры","Отличить доступный обмен файлом от неподтверждённой сквозной автоматизации"],ref(repos/"YuE2-Studio/app/components/RightSidebar.tsx","lrcToSrt(song."),ref(repos/"videosos/frontend/src/shared/utils/subtitles.ts","function parseSrt"),ref(repos/"videosos/frontend/src/features/docs/pages/03-projects.ts","9:16"),ref(repos/"videosos/README.ru.md","субтитры из расшифровки"))
question(11,["Определить именно повторное обращение об импорте MIDI в Chords","Связать #651 → #685 → 6.0.0 → #721","Повтор симптома не подтверждает новую регрессию без воспроизведения на версиях"],*midi)
dest=Path(__file__).with_name("evaluation-extra.json")
content=json.dumps(extra,ensure_ascii=False,indent=1).encode()
if dest.exists():assert dest.read_bytes()==content
else:dest.write_bytes(content)
print(len(extra),sum(len(x["refs"])for x in extra),hashlib.sha256(content).hexdigest())
