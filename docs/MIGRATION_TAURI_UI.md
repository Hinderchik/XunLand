# Миграция UI XunLand на Tauri v2 (React + TS + Tailwind + Framer Motion)

Цель: заменить GTK4/Cairo-слой (`src/ui.rs`, `src/render.rs`) на WebView-рендер Tauri v2,
сохранив весь Rust-бэкенд (MPRIS/zbus, PulseAudio, системные мониторы, слой-шелл/WM) как
системные хуки. Окно: без рамки, прозрачное, всегда поверх, без иконки в таскбаре,
клик-сквозь в прозрачных областях, пружинная анимация раскрытия «острова».

---

## 1. Анализ текущей структуры (что остаётся, что уходит)

Текущий код (~4900 строк, 20 файлов) уже разделён по слоям — это главное преимущество:

| Модуль | Роль | Решение |
|---|---|---|
| `src/main.rs` | сборка сервиса, tokio-рантайм, поллинг, hot-reload конфига | **остаётся**, становится `setup` Tauri-приложения |
| `src/dbus/mpris.rs` | MPRIS-клиент (zbus 6) | **остаётся без изменений** |
| `src/audio.rs` | PulseAudio/volume | **остаётся** |
| `src/system.rs` | CPU/RAM/GPU(hmon/NVML)/батарея/Bluetooth | **остаётся** |
| `src/wm/*` | KWin/Hyprland/Sway-бэкенды | **остаётся** (часть переезжает в слой окна) |
| `src/model.rs` | DTO: `MediaState`, `AudioState`, `WmSnapshot`, `NotificationItem` | **остаётся**, добавляется `#[derive(Serialize)]` → это контракт событий для фронтенда |
| `src/config.rs` | `Config`, `sanitized()`, save, watcher | **остаётся**, расширяется настройками позиции |
| `src/ipc.rs` | `/tmp/xunland.sock`, toggle | **остаётся** |
| `src/theme.rs` | палитра, акценты | **переезжает в TS** (`ui/src/theme.ts`), Rust присылает только извлечённую палитру обложки |
| `src/physics.rs` | пружина, сглаживание | **удаляется** → Framer Motion `spring` |
| `src/render.rs` | Cairo/Pango: `draw_collapsed`, `draw_expanded_h/v`, `draw_bubble`, `draw_menu`, `Layout`/`Rect`/`Action` | **удаляется** → React-компоненты + Tailwind |
| `src/ui.rs` | gtk4-layer-shell окно, input-region, диспатч кликов | **заменяется** слоем `src-tauri/src/linux.rs` |
| `Cargo.toml` | `gtk4`, `adw3`, `gtk4-layer-shell`, `cairo`… | **переезжает в `src-tauri/Cargo.toml`** без GTK4/cairo/adw |

### Ключевой технический вывод (проверено по исходникам)

Tauri v2 на Linux = **GTK3 + WebKitGTK** (`tao 0.38` → `gtk 0.19`, `webkit2gtk-4.1`; на хосте уже есть: gtk 3.24.52, webkit2gtk 2.54.5, node 22.24).
Следовательно `gtk4-layer-shell` переиспользовать нельзя, и нужен один из путей посадки окна:

1. **`gtk-layer-shell` (GTK3-версия, пакет `gtk-layer-shell` / AUR).**
   Проверено в исходниках `tao-0.38.0`:
   - `tao` использует `gdk_wayland_window_set_use_custom_surface()` для окон без `decorations`
     (`platform_impl/linux/window.rs:193`), то есть создаёт surface, пригодный для layer-shell;
   - `gtk_layer_shell_init_for_window()` совместим с GTK3-window, созданным tao: он конвертирует
     его в layer-surface, ставит anchor/margin/layer/exclusive-zone;
   - raw-window-handle `WindowHandle::wayland()` даёт `wl_surface` (есть `wayland`-фича в `tao`/`wry`).
   Это даёт **нативные** `set_anchor`, `set_margin`, `set_layer`, `set_exclusive_zone`,
   `auto_exclusive_zone` — ровно то, чего не хватало в GTK4-версии (растягивание surfaces композитором).

2. **Запасной путь (если GTK3-связка не заведётся):** отдельный Wayland-клиент
   (`wayland-client` + `zwlr-layer-shell` из `wayland-protocols`), управляющий посадкой
   tao-окна, либо режим X11 (`x11rb`) с `_NET_WM_WINDOW_TYPE_DOCK`/ strut.

Уточнения, проверенные на этом хосте и в исходниках (2026-12-24):
- Arch **extra/gtk-layer-shell 0.10.1-1** (GTK3-версия, LGPL-3.0, зависит только от gtk3+wayland) —
  устанавливается обычным `pacman`, в отличие от недоступного `gtk4-layer-shell-0` pkg-config модуля;
- crates.io `gtk-layer-shell 0.8.2` / `-sys 0.7.2` помечены **UNMAINTAINED** и собраны под GTK 0.18
  (tao использует gtk 0.19) → брать не crate, а **ручной FFI-шим** (~10 функций C API:
  `gtk_layer_shell_init_for_window`, `set_layer`, `set_anchor`, `set_margin`,
  `set_exclusive_zone`, `auto_exclusive_zone`, `set_keyboard_mode`) через
  `#[link(name = "gtk_layer_shell")]` + `gtk 0.19`, уже используемый в `tauri`;
- tao для frameless-окна на Wayland ставит пустой titlebar `EventBox` (CSD),
  `window.rs:193` — это не `set_use_custom_surface`, поэтому layer-shell init должен вызываться
  **до первого `show()`** (окно в конфиге `visible: false`), сам `gtk_layer_shell` выполнит
  `gdk_wayland_window_set_use_custom_surface`;
- `skip_taskbar` на Wayland не нужен (layer-surface и так не в таскбаре), на X11 tao делает
  `set_skip_taskbar_hint` (`event_loop.rs:399`);
- текущая сессия: KDE Plasma 6 / **KWin Wayland** — первая целевая среда приёмки.

### Клик-сквозь (click-through)

- **X11:** tao реализует `set_ignore_cursor_events` через `input_shape_combine_region`
  (`platform_impl/linux/event_loop.rs:454`) → доступно из JS как `getCurrentWindow().setIgnoreCursorEvents(true)`.
- **Wayland:** слоя «острова» (`layer = overlay`, `anchor = <нужный край>`) сам по себе не перехватывает
  ввод там, где surface прозрачен, но shape-ввод в layer-shell нет. Решение — **композитору**:
  - **Hyprland:** `windowrulev2 = invisibletoggle 1, floating:0, title:^xunland$` (или `pseudographics`/`workspace`),
    пользовательская винтажа по `title`;
  - **Sway:** `for_window [title="xunland"] ...` + опционально `input-grab`;
  - **KWin (Plasma 6):** KWin scripting API (snippet `ClientScript`) по `WindowAdded`,
    либо `desktopeffects` через QDBUS;
  - **универсальный fallback:** остров не «кликает насквозь», а занимает ровно свою полосу
    (`exclusive_zone`) — клики по краям экрана всё равно достаются десктопу. Это ровно поведение
    Dynamic Island: кликабельна только пилюля.

Практическое решение, принятое в плане: **окно = точный размер контента (не фиксированный 800×800)**,
`exclusive_zone` по выбранному краю, кликабельны только пилюля и раскрытая панель,
плюс **глобальный хоткей** (Tauri global-shortcut) как гарантия доступа к острову в любом режиме.

---

## 2. Целевая архитектура

```
XunLand/
├── src-tauri/                 # Rust: только системные хуки + слой окна
│   ├── Cargo.toml             # tauri 2, zbus, tokio, serde, ...
│   ├── build.rs               # tauri-build
│   ├── tauri.conf.json        # окно, bundle, capabilities
│   ├── capabilities/default.json
│   ├── icons/
│   └── src/
│       ├── main.rs            # tauri::Builder + setup (перенос из src/main.rs)
│       ├── model.rs           # DTO + #[derive(Serialize)] (перенос из src/model.rs)
│       ├── config.rs          # + позиция острова
│       ├── ipc.rs             # /tmp/xunland.sock
│       ├── dbus/mpris.rs      # без изменений
│       ├── audio.rs           # без изменений
│       ├── system.rs          # без изменений
│       ├── wm/                # без изменений
│       ├── bridge.rs          # AppEvent → app.emit("island://event", payload)
│       └── linux/
│           ├── mod.rs         # детект X11/Wayland
│           ├── layer.rs       # gtk-layer-shell: anchor/margin/layer/exclusive
│           └── rules.rs       # генерация подсказок Hyprland/Sway/KWin
├── ui/                        # фронтенд
│   ├── package.json           # react, framer-motion, tailwind, @tauri-apps/api
│   ├── vite.config.ts
│   ├── tailwind.config.ts
│   ├── index.html
│   └── src/
│       ├── main.tsx
│       ├── App.tsx            # конечный автомат: collapsed → expanded → menu
│       ├── island/            # Island, MediaRow, AudioRow, NotifRow, SystemRow
│       ├── motion/spring.ts   # параметры пружины (stiffness/damping)
│       ├── theme.ts           # палитра (перенос src/theme.rs)
│       ├── state/useIsland.ts # подписка на события Tauri + локальный стор
│       └── settings/          # позиция, край, отступ, масштаб
└── docs/MIGRATION_TAURI_UI.md
```

Контракт «бэкенд ⇄ фронтенд» (один, платформо-независимый):

- события Rust → JS: `island://media`, `island://audio`, `island://system`, `island://wm`,
  `island://notification`, `island://config`;
- команды JS → Rust: `media_play_pause`, `media_next`, `media_prev`, `set_volume`,
  `set_side`, `set_offset`, `set_margin`, `set_scale`, `save_config`, `quit`;
- обложка передаётся как компактный JPEG (≤ 256 px, q80) в base64 data-URL внутри события
  (10–20 KB на трек, без отдельного asset-протокола);
- все DTO (`MediaState`, `AudioState`, …) сериализуются в **camelCase** (`#[serde(rename_all = "camelCase")]`),
  чтобы фронтенд и будущий Windows-бэкенд (SMTC) имели один и тот же контракт.

---

## 3. Пошаговый план

### Шаг 0. Подготовка окружения (проверено на этом хосте)
- `node 22.24`, `npm 10.9.9` — есть; `webkit2gtk-4.1` 2.54.5 и `gtk+-3.0` 3.24.52 — есть.
- Установить: `cargo install tauri-cli --version "^2"` (или `npm i -D @tauri-apps/cli`),
  **`sudo pacman -S gtk-layer-shell`** (extra, 0.10.1), `libayatana-appindicator3-dev` (tray), `librsvg2-dev`.
- Проверка перед миграцией: `pkg-config --modversion gtk-layer-shell`.

**Критерий:** `cargo tauri --version` печатает 2.x, `pkg-config --modversion gtk-layer-shell` ≠ ошибка.

### Шаг 1. Каркас Tauri-приложения (без GTK4)
- `cargo tauri init` в `src-tauri/` (или вручную `Cargo.toml` + `build.rs` + `tauri.conf.json`).
- `tauri.conf.json`:
  ```json
  "app": {
    "windows": [{
      "label": "island", "title": "xunland",
      "width": 380, "height": 44, "x": 0, "y": 0,
      "decorations": false, "transparent": true, "alwaysOnTop": true,
      "skipTaskbar": true, "resizable": false, "shadow": false,
      "visible": false, "focus": false, "effects": {"macosPrivacyWindow": false}
    }],
    "backgroundThrottling": false,
    "enableDeprecatedUpdaters": false
  },
  "build": { "beforeDevCommand": "npm run dev -C ui", "devUrl": "http://localhost:5173",
             "frontendDist": "../ui/dist" }
  ```
- `capabilities/default.json`: `core:window:default` + `core:window:allow-set-ignore-cursor-events`,
  `allow-set-always-on-top`, `allow-set-position`, `allow-set-size`, `allow-show`, `allow-hide`.
- Перенести `src/model.rs`, `src/config.rs`, `src/ipc.rs` как есть; `src/main.rs` →
  `tauri::Builder::default().setup(...)` с теми же tokio-задачами (`rt.enter()` паттерн сохранить).
- Убрать из зависимостей: `gtk4`, `adw3`, `gtk4-layer-shell`, `cairo-rs`, `pango`, `gdk-pixbuf`.

**Критерий:** `cargo tauri dev` открывает пустое прозрачное окно без рамки, без иконки в таскбаре,
`cargo tauri build` собирает `.deb`/`.AppImage`, в Output Log нет ошибок.

### Шаг 2. Посадка по краю экрана (слой Linux)
- `src-tauri/src/linux/layer.rs`: получить `wl_surface` из окна через raw-window-handle,
  вызвать `gtk_layer_shell_init_for_window` + `set_layer(overlay/above)` +
  `set_anchor(edge)` + `set_margin(edge, margin)` + `set_exclusive_zone(length)`
  (или `auto_exclusive_zone`), `set_keyboard_mode(on_demand)` — клавиатура острову нужна для future-поиска.
- Детерминированная геометрия: окно имеет **ровно размер видимого контента**
  (пилюля `W×44`, раскрытая панель `560×44` или `380×220`), размер меняется
  `appWindow.setSize()` при смене состояния (из JS, с capability), position — из anchor+margin,
  никаких «холстов» 800×800 (устраняет корневую причину текущего смещения капсулы и рассинхрона input-region).
- X11-ветка: `x11rb` → `_NET_WM_WINDOW_TYPE_DOCK`, strut по краю, `input_shape_combine_region`
  для клик-сквозь (уже есть в tao через `set_ignore_cursor_events`).
- `docs/`: готовые правила `hyprland.conf` / `sway` / KWin-script для click-through и «не прятать остров».

**Критерий:** скриншот `spectacle -b -n`: капсула прилегает к выбранному краю (±2 px),
центрирована по краю, не растягивается композитором; при `side = left|right|top|bottom` —
зеркально корректно.

### Шаг 3. Анимация раскрытия (Framer Motion)
- `ui/src/App.tsx`: конечный автомат состояний `collapsed | expanded | menu | hidden`,
  движение — `motion.div` с `transition={{ type: "spring", stiffness: 420, damping: 32, mass: 1 }}`
  и морфингом `width`/`height`/`borderRadius` (аналог Dynamic Island), содержимое —
  `AnimatePresence` + `layout`-анимации.
- Параметры пружины вынести в `ui/src/motion/spring.ts` (константы вместо `src/physics.rs`).
- Раскрытие запускается кликом по пилюле, сворачивание — кликом вне/Escape/таймаутом
  (`useAutoCollapse(6000)`).
- Рендер-слой: CSS-градиентная рамка 1.5 px (акцент из палитры обложки), squircle
  `border-radius: 22px`, фон `#0A0A0C` (OLED) или `rgba(10,10,12,.72)` + `backdrop-filter: blur(14px)`;
  без мультяшных теней и обводок (анти-мультяшный стандарт паспорта).

**Критерий:** раскрытие/сворачивание 300–450 мс, без «прыжков» layout, 60 fps;
`appWindow.setSize()` вызывается один раз на переход, край не «дёргается».

### Шаг 4. Перенос визуального контента из `render.rs` в React
Полный инвентарь того, что уже умеет Cairo-рендер, переносится 1-в-1 (это и есть фичи-чеклист):
- `draw_collapsed` → `<CollapsedPill>`: обложка-кружок, трек/артист (marquee), иконки
  воспроизведения/громкости, индикатор уведомлений, системные бейджи (CPU/GPU/батарея);
- `draw_expanded_h` / `draw_expanded_v` → `<ExpandedMedia>` (горизонтальная и вертикальная
  раскладка, выбор по краю и `max_length = 560`);
- `draw_bubble` → `<NotificationCard>`: заголовок/тело/иконка приложения, автоскрытие;
- `draw_menu` → `<IslandMenu>`: переключатели (звук, яркость, WM-workspaces), кнопка настроек;
- `Action`/`Layout` (хит-тесты) → нативные React-обработчики (`onClick`), ручной hit-testing не нужен.
- Типы TS генерируются из DTO (ручной `ui/src/types.ts` на базе `src/model.rs` + camelCase).

**Критерий:** функциональный паритет со снимками `/tmp/xl-screen.png`, `/tmp/xl-expanded.png`
(после — новые скриншоты `/tmp/xl-tauri-*.png`), плюс клик по пилюле и по уведомлению работает.

### Шаг 5. Мост событий и команды
- `src-tauri/src/bridge.rs`: единственный владелец `AppEvent` → `emit("island://…")`;
  батчинг (до 16 мс) + сериализация DTO (camelCase) + сжатие обложки (JPEG 256/q80) в Rust.
- `ui/src/state/useIsland.ts`: `listen()` + `invoke()`; локальный стор (zustand или reducer),
  оптимистичные UI-изменения (громкость/плей) с подтверждением событием.
- Команды: `#[tauri::command]` обёртки над существующими сервисами (`media_next`, `set_volume`, …)
  — бизнес-логика не переезжает во фронтенд.
- Сохранить CLI-поведение: `xunland toggle` → `src-tauri/src/ipc.rs` вызывает тот же
  `AppEvent::Toggle` (плюс `tauri:///`-команда для тестов).

**Критерий:** `playerctl play-pause` и клик по кнопке в UI дают одинаковое состояние;
нет утечки каналов при 1000 событий/мин (проверка `--features tauri/tracing`).

### Шаг 6. Настройки позиции и масштабирования (пользовательский фичи-требование)
- `src/config.rs`: расширить `[geometry]` →
  `side = "left|right|top|bottom"`, `offset = 0.0` (вдоль края), `margin = 12.0`,
  `scale = 1.0`, `exclusive = true`, `anchor_monitor = 0`;
  `sanitized()` нормализует, `save()` уже есть, hot-reload-watcher уже есть.
- `ui/src/settings/`: панель настроек в самом острове: край (4 стрелки), слайдеры отступа/смещения/масштаба,
  «приклеить к краю», режим фона (solid/glass), горячая клавиша;
  сохранение → `invoke("save_config")` → тот же `~/.config/xunland/config.toml`.
- Rust применяет новые значения мгновенно: `set_margin`/`set_anchor` (Wayland) или
  strut+`move_window` (X11) без рестарта.

**Критерий:** смена края/отступа видна на экране за < 100 мс, после перезапуска позиция та же,
старый `config.toml` (без новых ключей) грузится без ошибок.

### Шаг 7. Производительность и размер (требование «всегда на экране»)
- Фронтенд: Vite build без sourcemap в релизе, один CSS-бандл, Tailwind JIT (purge),
  без тяжёлых зависимостей (framer-motion ≈ 30 KB gz — acceptable);
- WebKitGTK: `visible: false` до первого кадра, `backgroundThrottling: false`,
  анимации только `transform`/`opacity` (compositor-only), никаких `box-shadow` на весь кадр;
- Rust: релиз-профиль `lto = "fat"`, `codegen-units = 1`, `strip = true`,
  убрать GTK4/adw/cairo из бинаря → ожидаемо **меньше текущих 7.7 MB** по основной бинаре,
  но плюс системная зависимость WebKitGTK (не в бинаре);
- замеры: RSS простоя (`ps -o rss`), 1000 событий (`perf stat`), FPS раскрытия
  (`webkit` frame timings / `perf`), время старта (`hyperfine`).

**Критерий:** RSS простоя ≤ 180 MB (WebViewGTK), CPU простоя ≤ 1 %, раскрытие ≥ 55 fps.

### Шаг 8. Тесты, CI, релиз
- Rust: unit-тесты геометрии (`side/offset/margin → anchor/exclusive`), serde-контракт
  (snapshot DTO), тест «старый конфиг грузится»; 3 существующих теста переносятся.
- Фронтенд: vitest для стейт-машины (collapsed→expanded→menu) и клик-обработчиков;
  Playwright-скриншотные снапшоты (опционально, в CI на Xvfb).
- `.github/workflows/ci.yml`: добавить `arch`-контейнер с `webkit2gtk-4.1`, `gtk-layer-shell`,
  `node22`, кэш npm + cargo, `cargo tauri build`;
- `.github/workflows/release.yml`: собирать AppImage + `.deb` + tar.gz (как сейчас),
  активировать `tauri-action` (он же формирует updater-артефакты), тег `v0.2.0`;
- `README.md` + `config/config.toml`: новые ключи `[geometry]`, правила композитора,
  секция «Почему Tauri» (размер/RAM/без C++).

**Критерий:** CI зелёный, релизный ассет скачивается и запускается на Arch без GTK4.

### Шаг 9. Подготовка к Windows (без переписывания UI)
- `src-tauri/src/windows/`: `smtc` (SystemMediaTransportControls) + `CoreAudioEndpointVolume`
  (через `windows` crate) — реализуют те же trait-границы, что `dbus/mpris.rs` и `audio.rs`;
  сейчас зафиксировать trait-обёртки: `MediaService`, `AudioService`, `SystemInfoService`,
  `OverlayPlacement` (layer-shell ⇄ `SetWindowPos`/`WS_EX_LAYERED`/`WS_EX_TOOLWINDOW`).
- Позиционирование: `tauri` window + `WS_EX_TOOLWINDOW` (нет таскбара), `SetWindowPos HWND_TOPMOST`,
  click-through через `WS_EX_TRANSPARENT` +Regions; анимация — та же (фронтенд не меняется).

**Критерий:** `cargo tauri build --target x86_64-pc-windows-msvc` компилируется (в CI на windows-latest),
UI-код не содержит Linux-специфики кроме `src-tauri/src/linux/`.

### Шаг 10. Удаление GTK4-слоя
Только после зелёных шагов 1–8 и ручной приёмки на экране:
- удалить `src/ui.rs`, `src/render.rs`, `src/physics.rs`, `src/theme.rs`;
- вынести `src/` → `src-tauri/src/`, переименовать crate `xunland` → `xunland-app` (+ `xunland-core` для сервисов, если удобно);
- в коммите — таблица соответствия «Cairo-функция → React-компонент» для истории.

---

## 4. Риски и решения

| Риск | Решение |
|---|---|
| `gtk-layer-shell` (GTK3) crate unmaintained / GTK версия не совпадает | брать C-библиотеку из `extra/gtk-layer-shell` и писать свой тонкий FFI-шим под gtk 0.19; fallback-путь: отдельный `wayland-client` + `zwlr-layer-shell` клиент-прослойщик |
| tao может не отдавать нужный `wl_surface` момент для `init_for_window` | `on_window_created` hook + raw-window-handle; при неудаче — пересоздать окно с `visible:false` и привязать слой до `show` |
| Wayland-клики: остров не принимает клики, если композитор глушит overlay | `exclusive_zone` + хоткей global-shortcut + документированные правила Hyprland/Sway/KWin |
| WebKitGTK RSS выше Cairo | окно = минимальный размер контента, compositor-only анимации, `visible:false` до кадра, лимит обложки 256 px |
| Двойной стек (GTK4 UI + Tauri) во время миграции | миграция флагами: `--ui=gtk` (legacy) / `--ui=tauri` в `main.rs`, пока шаг 10 не выполнен |
| Hot-reload конфига и IPC должны жить вне WebView | остаются в `setup` (tokio), как сейчас |

## 5. Порядок приёмки (каждый шаг — отдельный коммит и тег-кандидат)

1. каркас: пустое прозрачное окно поверх всех, без таскбара;
2. посадка: прилегание к краю ±2 px на KWin Wayland 1440×900 (скриншот-доказательство);
3. анимация: пружинное раскрытие 560 px, ≥ 55 fps;
4. контент: паритет пилюли/панели/меню/баббла с Cairo-версией;
5. мост: MPRIS/громкость/система через события+команды, CLI `toggle` работает;
6. настройки: край/смещение/масштаб живьём и после рестарта;
7. метрики: RSS/старт/размер бинаря не хуже текущих;
8. CI+release: v0.2.0 с ассетами; 9) Windows-скелет; 10) удаление GTK4.
