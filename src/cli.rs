//! Command line interface.

use std::path::PathBuf;

use clap::Parser;

use crate::config::Side;

#[derive(Parser, Debug, Clone)]
#[command(
    name = "xunland",
    version,
    about = "XunLand — динамический остров для Linux (Wayland / layer-shell)",
    long_about = "XunLand — ультра-плавный Dynamic Island для рабочего стола Linux.\n\n\
Запуск без аргументов запускает остров. Повторный запуск с --toggle сворачивает или \
разворачивает уже работающий экземпляр через IPC-сокет /tmp/xunland.sock."
)]
pub struct Cli {
    /// Грань экрана, у которой закреплён остров (переопределяет config.toml на время сеанса).
    #[arg(long, value_enum)]
    pub side: Option<Side>,

    /// Свернуть/развернуть уже запущенный XunLand через /tmp/xunland.sock.
    #[arg(long)]
    pub toggle: bool,

    /// Путь к файлу конфигурации (по умолчанию ~/.config/xunland/config.toml).
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Напечатать путь к конфигу и значения по умолчанию, затем выйти.
    #[arg(long)]
    pub print_config: bool,
}
