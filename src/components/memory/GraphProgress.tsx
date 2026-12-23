import { useEffect, useState } from "react";
import { getGraphProgress } from "../../lib/tauri";

const phases = ["Отправлен запрос", "Чтение сущностей", "Сущностей прочитано", "Связей проверено",
  "Проверка связей завершена", "Записей памяти", "Страниц прочитано", "Страниц для связывания",
  "Сборка графа", "Проверка доступа к страницам", "Получение данных"];
export function GraphProgress({id, compact, waitingPoints}: {id: string; compact?: boolean; waitingPoints?: boolean}) {
  const [[stage, count], update] = useState([0, 0]);
  const [seconds, tick] = useState(0);
  useEffect(() => {
    const start = performance.now();
    let stop = false;
    let busy = false;
    let seen = false;
    const timer = window.setInterval(async () => {
      tick(Math.floor((performance.now() - start) / 1000));
      if (busy || waitingPoints) return;
      busy = true;
      try {
        const state = await getGraphProgress(id);
        if (stop) return;
        if (state) { seen = true; update(state); }
        else if (seen) update([10, 0]);
      } catch { /* A progress failure must not cancel the data request. */ }
      finally { busy = false; }
    }, 500);
    return () => { stop = true; window.clearInterval(timer); };
  }, [id, waitingPoints]);
  const steps = compact ? [1,2,3,4,9,10] : [1,2,3,4,5,6,7,8,9,10];
  const done = waitingPoints ? steps.length : steps.filter(s => s < stage).length;
  return <div className="kg-progress" role="status">
    <div><strong>{waitingPoints ? "Загрузка точек истории" : phases[stage]}{count && !waitingPoints ? ": " + count.toLocaleString("ru") : ""}</strong><span>{seconds} с</span></div>
    <progress aria-label="Этапы загрузки графа" value={done} max={steps.length} />
    <small>Завершено этапов: {done} из {steps.length}{!stage && seconds >= 3 && !waitingPoints ? " · ждём подтверждения сервера" : ""}</small>
  </div>;
}
