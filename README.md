# EarCode

**Агент для работы с кодом. Сначала проверьте правку, потом применяйте.**

Откройте проект, подключите локальную или облачную модель и попросите её изменить код. **Lab** может запустить одну и ту же команду на исходном коде и на предложенной правке, не меняя оригинал.

[Скачать EarCode](https://github.com/Belvist/earcode/releases/latest) · [Что нового в 0.3.3](https://github.com/Belvist/earcode/releases/tag/v0.3.3) · [English](README.en.md)

![EarCode 0.3.3: редактор, чат и правка, которую ещё нужно проверить](https://github.com/Belvist/earcode/releases/download/v0.3.3/EarCode-0.3.3-Editor.png)

## Скачать

| Платформа | Пакет |
| --- | --- |
| macOS 13.5+ · Apple Silicon | [DMG](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-macOS-arm64-local.dmg) |
| Linux · x86-64 | [tar.gz](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-linux-x86_64.tar.gz) |
| Linux · ARM64 | [tar.gz](https://github.com/Belvist/earcode/releases/download/v0.3.3/EARAI-0.3.3-linux-arm64.tar.gz) |

На Mac перенесите `EarCode.app` из DMG в «Программы». Сборка подписана ad hoc, без нотариализации Apple. На Linux распакуйте архив целиком, запустите `./earai --web /путь/к/проекту` и откройте локальную ссылку из терминала. [Контрольные суммы](https://github.com/Belvist/earcode/releases/download/v0.3.3/SHA256SUMS).

Уже установили EarCode? Проверьте обновление в настройках. В 0.3.3 прежнее имя файла `EARAI.app` может сохраниться после автообновления.

## Первая задача

1. Откройте свою папку проекта или встроенный Playground.
2. В **Настройки → Модели** подключите Ollama, LM Studio или OpenAI-совместимый адрес, например OpenRouter. EarCode не включает модель; облачный провайдер получает контекст, отправленный в запросе.
3. В режиме **Агент** попросите исправить конкретную ошибку. Посмотрите предложенную правку, запустите сравнение в **Lab** и решите, применять ли её. Для Lab нужен Docker.

В 0.3.3 новый вид и облачко Ear находятся в **Настройки → Интерфейс → Рабочая область → Редактор**. Встроенный веб-браузер и Computer Use отличаются: управление окнами macOS в этой поставке отключено.

[Руководство по Lab](LAB.md) · [Рабочая область и несколько задач](docs/WORKSPACE.md) · [Контекст и лимиты](docs/CONTEXT.md) · [История версий и подробная инструкция](https://github.com/Belvist/earcode/blob/v0.3.3/README.md)
