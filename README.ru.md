<div align="center">

<img src="app/icons/128x128.png" alt="" width="96" height="96" />

# Wenlan

**Узнайте, почему команда приняла решение, что изменилось позже и на какой источник может сослаться ИИ-агент.**

[![Быстрый старт](https://img.shields.io/badge/Быстрый_старт-CLI-7c3aed?style=for-the-badge)](#быстрый-старт)
[![Изменения](https://img.shields.io/badge/Форк-Изменения-0078D6?style=for-the-badge)](docs/fork-history.md)
[![Donate](https://img.shields.io/badge/Поддержать-Разработку-ff69b4?style=for-the-badge)](DONATE.ru.md)

[![Core](https://img.shields.io/badge/core-Apache_2.0-blue?style=flat-square)](LICENSE)
[![App](https://img.shields.io/badge/app-AGPL_3.0-blue?style=flat-square)](app/LICENSE)
[![Stars](https://img.shields.io/github/stars/timoncool/wenlan?style=flat-square)](https://github.com/timoncool/wenlan/stargazers)
[![Last commit](https://img.shields.io/github/last-commit/timoncool/wenlan?style=flat-square)](https://github.com/timoncool/wenlan/commits/main)

[English](README.md) · **Русский**

![Страница демонстрационной библиотеки Wenlan](docs/assets/screenshots/v019-wiki-reading.png)

</div>

## Что такое Wenlan

[Wenlan](https://github.com/wenlan-app/wenlan) — локальная база знаний. Форк помогает проследить историю решения по переписке, заметкам, обращениям и выпускам. Страницы со ссылками на источники доступны и человеку, и ИИ-агенту.

Например, в описании выпуска написано, что ошибку импорта исправили. Через неделю обращение открыли снова. Важно видеть оба события с датами и ссылками: повторная жалоба заслуживает внимания, но сама по себе не доказывает, что ошибка вернулась.

## Что изменилось в форке

| Задача | Что добавили |
| --- | --- |
| Подключить проект | Профиль источников, чтение диалогов Claude Code и Codex, снимки Git на заданных ревизиях и хронологию событий GitHub. |
| Найти пропуски | Раздельный учёт ошибок чтения, точных дублей, спорных фрагментов и недостающих результатов. |
| Сохранить контекст | Очистку вывода терминала и обратимую дедупликацию со ссылками на каждое вхождение. |
| Выбрать способ обработки | Управление локальной моделью, OpenAI Batch и параллельные запросы Responses с учётом состояния каждого запроса. |
| Продолжить после сбоя | Ответы, ошибки проверки и запись страниц учитываются отдельно. Сбой записи не требует заново оплачивать генерацию. |
| Проверить вывод | Из вики и графа можно перейти к подтверждающему фрагменту. В режиме знаний о продукте вызовы функций не добавляются автоматически как связи. |
| Работать с большой библиотекой | Обновление векторного индекса на совместимых GPU под Windows, индексы для поиска, групповую запись и постраничный просмотр. |
| Передать знания агенту | Автоматическую подстановку контекста в Codex и проверку выдачи в дополнение к штатным инструментам MCP. |

[История и причины изменений](docs/fork-history.md) · [201 коммит разработки](docs/fork-commits.md) · [Выпуски оригинала](CHANGELOG.upstream.md)

## Быстрый старт

**1. Соберите форк.** Нужны Git и Rust с Cargo. Для GPU проверьте [требования под Windows](CUDA-WINDOWS.md). Собирайте CLI и сервер отдельно, чтобы совпадали контрольные суммы при проверке.

```sh
git clone https://github.com/timoncool/wenlan.git
cd wenlan
cargo build --locked --release -p wenlan --bin wenlan
cargo build --locked --release -p wenlan-server --bin wenlan-server
```

**2. Укажите источники.** Создайте рабочую папку вне репозитория и положите в неё [профиль project.json](docs/project-batch.md). Если нужны ранние решения, укажите прежние имена проекта и расположение архивов.

**3. Проверьте план локально.** Подставьте путь к рабочей папке в PowerShell:

```powershell
$workspace = 'D:\Knowledge\MyProject'
$cli = '.\target\release\wenlan.exe'
& $cli repo batch --workspace $workspace audit
& $cli repo batch --workspace $workspace prepare
& $cli repo batch --workspace $workspace verify
& $cli repo batch --workspace $workspace status
```

Эти команды не передают текст модели и не создают страницы. Сначала проверьте пропуски и спорные материалы. [Responses и Batch](docs/project-batch.md#regular-responses-live-import) передают текст внешнему провайдеру. Запросы, в том числе повторные, платные. Выберите один режим для каждого материала. Храните ключи, архивы и ответы вне Git.

## Для ИИ-агентов

Через MCP агент сам запрашивает информацию. [Интеграция с Codex](docs/project-batch.md#automatic-prompt-context) подставляет контекст при вводе запроса. Её нужно включить отдельно от MCP. [Проверьте выдачу](docs/project-batch.md#check-the-real-retrieval-path) на вопросе, ответ на который можно сверить с первоисточником.

## Состояние проекта

Форк распространяется в исходниках. В сборках оригинала этих изменений нет. Проверка цитаты не гарантирует верность вывода. На страницах и в графе могут оставаться технические имена. Изменение правил импорта не переписывает старые записи.

## Скриншоты

Пространство и источники в демонстрационной библиотеке Wenlan.

![Пространство](docs/assets/screenshots/v019-space.png)
![Источники](docs/assets/screenshots/v019-sources.png)

## Как всё устроено

Wenlan отмечает происхождение фрагментов, объединяет точные повторы и готовит запросы. Перед записью страниц и связей программа сверяет утверждения с источниками. Если запись прервалась, сначала [примените сохранённые ответы локально](docs/project-batch.md#replaying-a-local-projection-after-an-interrupted-publication).

## Авторы

- **Nerual Dreming** — [Telegram](https://t.me/nerual_dreming) | [neuro-cartel.com](https://neuro-cartel.com) | [ArtGeneration.me](https://artgeneration.me)
- **[wenlan-app](https://github.com/wenlan-app/wenlan)** — оригинальный Wenlan и его участники

## Благодарности

В основе форка — Wenlan 0.23.4. Локальную библиотеку, Steep, Atlas и сервер MCP создали [авторы Wenlan](README.upstream.md).

## Поддержать разработку

<!-- donate:start -->
<p>
<a href="https://app.lava.top/products/b2b5622d-76aa-4f3f-a551-863974877dc5/46fa7e6f-7a34-4c7c-b171-fab47d03eae0?currency=USD"><img src=".github/donate/ru-lava-button-0bfddc4f.svg" alt="Из любой страны, в том числе из Китая. Разовый донат · Ежемесячная поддержка. Visa · Mastercard · Apple Pay · PayPal · JCB · Diners Club · Discover · PIX · SEPA · iDEAL / Wero · Bancontact · MB WAY · «Мир» · СБП" width="450"></a>&nbsp;&nbsp;<a href="https://boosty.to/neuro_art"><img src=".github/donate/ru-boosty-button-48d10290.svg" alt="Из России, Беларуси и СНГ. Ежемесячная подписка. Visa / Mastercard из любой страны (USD, EUR) · карты РФ («Мир») · СБП · SberPay" width="370"></a>
</p>
<p>
<a href="DONATE.ru.md"><b>Все способы поддержки с инструкциями</b></a>
</p>
<!-- donate:end -->

## История звёзд

<a href="https://github.com/timoncool/wenlan/stargazers">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="docs/stars-dark.svg" />
   <source media="(prefers-color-scheme: light)" srcset="docs/stars-light.svg" />
   <img alt="История звёзд" src="docs/stars-light.svg" />
 </picture>
</a>

## Лицензия

Ядро, CLI и MCP — [Apache-2.0](LICENSE). Приложение и интерфейс — [AGPL-3.0-only](app/LICENSE).
