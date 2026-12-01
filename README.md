# Anna

Anna собирает заметки о живом интерфейсе macOS, Windows, Safari, Google Chrome и Microsoft Edge в одну сессию ревью. На macOS требуется macOS 26 или новее.

## Локальная сборка (macOS)

Откройте `Anna.xcodeproj`, выберите схему **Anna** и запустите приложение. Проект подписывает локальную сборку сертификатом **Apple Development**. На другом Mac войдите в Apple Account в **Xcode → Settings → Accounts** и выберите свою Personal Team для таргетов Anna и AnnaSafari (CLI `anna` собирается из Rust-крейта `crates/anna-cli`).

Если раньше вы запускали Anna с ad-hoc подписью, после перехода на Apple Development один раз выдайте разрешения заново. В **Safari → Settings → Extensions** включите подписанное расширение Anna и разрешите доступ к нужным сайтам.

Команда `anna` находится в `Anna.app/Contents/Helpers/anna`. Добавьте этот каталог в `PATH` оболочки, из которой запускается агент. Проверьте доступность командой `anna --help`.

Чтобы собрать приложение из терминала:

```sh
mise trust
mise install
mise run build
```

Чтобы запустить сборку:

```sh
open .build/safari-local/Build/Products/Debug/Anna.app
```

## Chrome-компаньон

1. Соберите и запустите Anna.
2. Из каталога проекта выполните `Chrome/install-dev.sh`. Скрипт готовит папку расширения и регистрирует встроенный helper для текущего пользователя. Для сборки в другом каталоге передайте путь к `Anna.app` первым аргументом.
3. Откройте `chrome://extensions`, включите **Developer mode** и нажмите **Load unpacked**. Выберите путь, который напечатал скрипт.
4. Откройте обычную HTTP(S)-страницу и запустите выбор через `⌃⇧A` или меню Anna. Chrome передаёт снимок нативному helper через Native Messaging. Helper обменивается данными с Anna через Unix-сокет текущего пользователя.

После изменения JavaScript повторите шаг 2 и нажмите **Reload** на карточке Anna в Chrome.

## Ревью

1. Откройте нужное приложение или сайт. Нажмите `⌃⇧A` или выберите **Select Element** в меню Anna в строке меню macOS. Для нативного захвата выдайте запрошенные разрешения Accessibility и Screen & System Audio Recording.
2. Наведите курсор на цель и нажмите на неё. Для ручной области выберите **Select Area** в меню Anna и выделите прямоугольник. Escape отменяет выбор.
3. Напишите комментарий в поле рядом с выбором. **Shift+Enter** переносит строку, **Enter** добавляет заметку, **Esc** отменяет. После добавления **Undo** доступен пять секунд или до начала следующего выбора. Повторите для следующих состояний интерфейса.
4. Выберите **Copy for Agent** в меню Anna и вставьте промпт в нужный чат. В Review все заметки отмечены для экспорта по умолчанию. Чтобы отправить часть, снимите галочки с остальных и нажмите **Copy Selected for Agent**. Локальный агент вызывает `anna get <id>` и открывает PNG по путям из Markdown. Рамка отмечает выбранный элемент или область, номер совпадает с номером заметки в экспорте, а точка отмечает клик при выборе элемента.

Портрет Anna в строке меню показывает режим. Три точки означают запуск выбора. Искра означает, что можно навести курсор и выбрать элемент.

## Сессии и экспорты

- **New Session…** очищает текущий черновик. Сохранённые экспорты остаются доступны.
- **Copy for Agent** выдаёт команду с номером экспорта, например `anna get 1`. Повторное копирование того же набора в том же порядке с теми же комментариями использует номер действующего экспорта. Каждый новый экспорт получает следующий номер. Старые команды с UUID действуют до истечения срока экспорта.
- Экспорты действуют семь дней. Anna удаляет просроченные файлы при запуске, раз в час, пока открыта, и перед новым экспортом.

Снимки и заметки хранятся в `~/Library/Application Support/Anna` (macOS) или `%LOCALAPPDATA%\Anna` (Windows). Safari выбирает элементы в основном документе обычной HTTP(S)-страницы. На время выбора Anna открывает одноразовое локальное соединение на `127.0.0.1` для получения снимка.

## Windows

Готовый установщик `AnnaSetup.exe` публикуется в GitHub Releases при пуше тега `v*` (`.github/workflows/release.yml`). Установщик ставит `Anna.exe`, `anna-chrome-host.exe` и CLI `bin\anna.exe` в `%LOCALAPPDATA%\Anna` без прав администратора, добавляет `bin\` в пользовательский `PATH` и создаёт ярлык в меню «Пуск». Приложение проверяет новые релизы в фоне и по пункту **Check for Updates...** в трее.

Локальная кросс-сборка и линт Windows-бинарей из Rust workspace (`crates/`) через `mise` и `cargo-xwin`:

```sh
MISE_ENV=vm mise install
MISE_ENV=vm mise run win:clippy
MISE_ENV=vm mise run win:build
```

Собранные бинарники лежат в `target/x86_64-pc-windows-msvc/release/` (`anna-win.exe` упаковывается как `Anna.exe`). Для регистрации Chrome/Edge-компаньона выполните `Chrome/install-dev.ps1`.

Проверка на Windows 11 VM (UTM + `cua-driver`, снимок `clean` в `prichal-win`):

```sh
MISE_ENV=vm mise run vm:win:run
```

## Проверки

```sh
mise run verify
```

По отдельности доступны `mise run biome`, `mise run knip`, `mise run swiftlint`,
`mise run periphery`, `mise run rust:clippy`, `mise run rust:test` и `mise run test`. `mise run biome:fix` применяет безопасные
автоисправления Biome, `mise run swiftlint:fix` исправляет стиль Swift. Periphery
анализирует схему **Anna** со сборкой без подписи.
