# XunLand

Ультра-плавный **Dynamic Island** для рабочего стола Linux на GTK4 + `gtk4-layer-shell` + физике пружин.
Написан на Rust (edition 2024, Blueprint-free, один бинарник `xunland`, App ID `org.xunkal1.XunLand`).

Работает на **KDE Plasma 6 (Wayland)**, **Hyprland** и **Sway** — везде, где есть `zwlr_layer_shell_v1`.

---

## Возможности

- **4 грани экрана** (`left | right | top | bottom`), вертикальная и горизонтальная раскладка, принудительный поворот контента `0 / 90 / 180 / 270`.
- **Физика пружин**: собственный демпфированный осциллятор (`stiffness`, `damping`, `mass`) для геометрии, позиции, радиуса и прозрачности — с упругим overshoot, 60–144 FPS по тику композитора.
- **Click-through**: прозрачное layer-shell окно фиксированного размера; область ввода (Wayland input region) пересчитывается каждый кадр и охватывает только капсулу, карточку и «пузырь».
- **Double Island**: отсоединённый live-activity «пузырь» (уведомление / таймер / играющий трек / файлы), пружинно отделяется и притягивается обратно.
- **MPRIS2**: Firefox / Zen / Chrome / Spotify / mpv / VLC / Telegram и любой другой MPRIS-плеер; обложка (с кэшем), палитра для градиентной рамки, эквалайзер, перемотка, play/pause, next/prev, несколько плееров.
- **Рабочие столы и активное окно**: KWin (`org.kde.KWin.VirtualDesktopManager`), Hyprland (unix-socket IPC), Sway (i3bar JSON IPC). Автоскрытие в fullscreen.
- **Уведомления** `org.freedesktop.Notifications`: режим `monitor` (пассивный `BecomeMonitor`, не конфликтует с Plasma/dunst/mako/swaync) или `daemon` (полноценный сервер уведомлений).
- **Звук**: PulseAudio / PipeWire-pulse через `libpulse-binding` (громкость, mute, микрофон, OSD).
- **Железо**: CPU / RAM / uptime / load из `/proc`, температура из hwmon, NVIDIA GPU через NVML, батарея через UPower, Bluetooth через BlueZ.
- **Таймер, секундомер, полочка файлов** (drag-and-drop файлов на остров).
- **Управление**: наведение (магнитное расширение), ЛКМ, СКМ, ПКМ (контекстное меню: грань, поворот, тема, blur, mute, автоскрытие, выход), колесо мыши.
- **Горячий конфиг** `~/.config/xunland/config.toml` (перечитывается по сохранению), CLI `--side`, `--toggle` через IPC-сокет `/tmp/xunland.sock`.

---

## Установка зависимостей (Arch Linux / CachyOS)

```bash
sudo pacman -S --needed base-devel git rust cargo pkgconf \
    gtk4 gtk4-layer-shell libadwaita pango cairo glib2 gdk-pixbuf2 \
    dbus dbus-broker libpulse pipewire-pulse \
    libxkbcommon wayland wayland-protocols \
    clang
# опционально: NVIDIA
sudo pacman -S --needed nvidia-utils nvidia-utils-libs
```

> Требуется **Rust 1.93+** и **GTK 4.16+**, **libadwaita 1.5+**, **gtk4-layer-shell 1.3+**.
> На CachyOS пакеты ставятся тем же `pacman -S` (репозитории CachyOS совместимы с Arch).

## Сборка

```bash
git clone <repo> xunland   # или скопируйте каталог проекта
cd xunland
cargo build --release
# бинарник: target/release/xunland
```

Установка:

```bash
sudo install -Dm755 target/release/xunland /usr/local/bin/xunland
```

## Запуск

```bash
xunland                       # запустить остров (конфиг создаётся при первом запуске)
xunland --side top            # разово переопределить грань
xunland --toggle              # свернуть / развернуть уже запущенный экземпляр (IPC /tmp/xunland.sock)
xunland --config ./my.toml    # свой файл конфигурации
xunland --print-config        # показать путь к конфигу и значения по умолчанию
RUST_LOG=xunland=debug xunland
```

Повторный запуск без `--toggle` обнаруживает занятый сокет и завершается с подсказкой.

### Автозапуск (systemd user)

`~/.config/systemd/user/xunland.service`:

```ini
[Unit]
Description=XunLand Dynamic Island
After=graphical-session.target
PartOf=graphical-session.target

[Service]
ExecStart=/usr/local/bin/xunland
Restart=on-failure
RestartSec=2
Environment=RUST_LOG=xunland=info

[Install]
WantedBy=graphical-session.target
```

```bash
systemctl --user daemon-reload
systemctl --user enable --now xunland.service
```

---

## Композиторы

### KDE Plasma 6 (Wayland)
- Работает из коробки через `zwlr_layer_shell_v1`.
- Рабочие столы: `org.kde.KWin.VirtualDesktopManager` (плазма 6+), переключение `setCurrent(id)`.
- `theme = "glass"` / `blur = true`: полупрозрачный слой; для настоящего blur включите эффект «Размытие» (Blur) в параметрах рабочего стола.
- Уведомления Plasma: `notifications.mode = "monitor"` (по умолчанию) — остров показывает копию уведомлений, не перехватывая их. `mode = "daemon"` заменит системный сервер уведомлений (отключите Plasma-уведомления или выберите режим `monitor`).

### Hyprland
```conf
layerrule = blur, xunland
layerrule = ignorezero, xunland
layerrule = noanim, xunland
```
`wm.backend = "auto"` сам определит Hyprland по `HYPRLAND_INSTANCE_SIGNATURE` (сокет `.socket.sock` в `$XDG_RUNTIME_DIR/hypr/<sig>` или `/tmp/hypr/<sig>`). Для `hide_fullscreen` и рабочих столов используется `j/workspaces`, `j/activeworkspace`, `j/activewindow`, `j/monitors`.

### Sway
`wm.backend = "auto"` использует `SWAYSOCK`/`I3SOCK` и протокол i3bar JSON (workspaces, focused window, fullscreen). Никаких shell-скриптов — только unix-socket IPC.

---

## Управление

| Действие | Результат |
|---|---|
| Наведение | Магнитное расширение свёрнутой капсулы (если `hover_expand = true`) |
| ЛКМ | Развернуть / свернуть; клики по кнопкам, слайдерам, вкладкам, рабочим столам, уведомлениям |
| СКМ | Play/Pause у медиа-модуля или закрыть верхнее уведомление |
| ПКМ | Контекстное меню: сторона экрана, поворот, тема, blur, mute, микрофон, автоскрытие, выход |
| Колесо | Громкость (в свёрнутом виде — медиа/рабочие столы в зависимости от курсора) |
| Перетаскивание файлов | Добавить на полочку файлов |

---

## Конфигурация

Файл: `~/.config/xunland/config.toml` (создаётся автоматически при первом запуске; горячая перезагрузка через `notify`).

```toml
[general]
side = "left"          # left | right | top | bottom
rotation = 0           # 0 | 90 | 180 | 270
margin = 14            # отступ от грани, px
monitor = ""           # "DP-1", "eDP-1"; пусто = основной
theme = "oled"         # oled | glass
opacity = 0.96         # 0.25..1.0
blur = true
hover_expand = true
hide_fullscreen = true
font_family = "Noto Sans"

[physics]
stiffness = 420.0
damping = 26.0
mass = 1.0
bubble_stiffness = 360.0
hover_stiffness = 520.0

[geometry]
collapsed_thickness = 46.0
collapsed_length = 208.0
expanded_thickness = 336.0
radius = 30.0
bubble_gap = 10.0
bubble_size = 62.0

[modules]
media = true
workspaces = true
system = true
audio = true
notifications = true
timer = true
shelf = true
battery = true
bluetooth = true
gpu = true

[timing]
audio_timeout_ms = 2200
notification_timeout_ms = 5500
osd_timeout_ms = 2400
hover_collapse_ms = 700
system_poll_ms = 1000
media_position_poll_ms = 1000

[media]
preferred_player = ""
artwork_size = 144
accent_fallback = "#4C8DFF"

[wm]
backend = "auto"       # auto | kwin | hyprland | sway
show_active_window = true

[notifications]
mode = "monitor"       # monitor | daemon | off  (смена mode применяется после перезапуска)
max_visible = 4
respect_timeout = true
```

Все значения при загрузке санитизируются (clamp), битый конфиг не роняет приложение. Изменения стороны/поворота/темы/blur/автоскрытия из контекстного меню сразу сохраняются в `config.toml`.

---

## Архитектура

```
src/
├── main.rs        — CLI, конфиг, tokio runtime, запуск сервисов, GTK Application
├── cli.rs         — clap-аргументы
├── config.rs      — схема, дефолты, sanitize, сохранение, watcher
├── ipc.rs         — unix-сокет /tmp/xunland.sock (toggle/ping)
├── model.rs       — общие снимки состояния, AppEvent, команды
├── physics.rs     — Spring (RK/полунеявный Эйлер с субшагами), ScalarSpring
├── theme.rs       — палитра из обложки, hex-цвета, декодирование арта
├── audio.rs       — PulseAudio/PipeWire (libpulse-binding), команды, OSD
├── system.rs      — /proc, hwmon, NVML, опрос
├── dbus/
│   ├── mod.rs           — общие декодеры zvariant
│   ├── mpris.rs         — MPRIS2: плееры, метаданные, арт, команды, seek
│   ├── notifications.rs — BecomeMonitor и daemon-режим
│   ├── upower.rs        — батарея
│   └── bluetooth.rs     — BlueZ ObjectManager
├── wm/
│   ├── mod.rs      — trait WindowManagerBackend, detect, spawn_wm
│   ├── kwin.rs     — KWin VirtualDesktopManager
│   ├── hyprland.rs — Hyprland unix-socket IPC
│   └── sway.rs     — Sway i3bar IPC
├── render.rs      — Cairo + Pango рендерер, Layout, Action, MenuAction
└── ui.rs          — layer-shell окно, input region, контроллеры, физика, события
```

- **Один поток GTK** рисует и анимирует; фоновые задачи tokio общаются с ним через `std::sync::mpsc` (`AppEvent`), а UI отправляет команды обратно по каналам.
- **Окно**: фиксированный прозрачный square 800×800 logical px, прижатый к грани через layer-shell anchors; вся анимация — внутри Cairo. Input region обновляется через `gdk::Surface::set_input_region` только при изменении набора прямоугольников.
- **DPI**: физические координаты указателя переводятся в логические с учётом масштаба поверхности и поворота.

---

## Лицензия

MIT
