mod agy;
mod config;
mod i18n;
mod init;
mod models;
mod profiles;
mod router;
mod state;
mod telegram;
mod ui;

use anyhow::{Context, Result};
use fs2::FileExt;
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

use crate::config::ResolvedConfig;
use crate::router::BotRuntime;

enum CliCommand {
    Run {
        config_path: PathBuf,
        env_file: Option<PathBuf>,
        check_only: bool,
    },
    Init {
        install_dir: PathBuf,
    },
    AddBot {
        install_dir: PathBuf,
    },
}

fn parse_cli() -> Result<CliCommand> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("init") | Some("add-bot")) {
        let is_add = args[0] == "add-bot";
        let mut install_dir = PathBuf::from("/opt/agy-tg-rs");
        let mut iter = args.into_iter().skip(1);
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--dir" | "-d" => {
                    install_dir = PathBuf::from(iter.next().context("missing value for --dir")?);
                }
                "--help" | "-h" => {
                    if is_add {
                        println!(
                            "agy-tg-rs add-bot — 向现有配置交互式追加新的 Telegram Bot\n\n\
                             USAGE:\n  agy-tg-rs add-bot [--dir <install_dir>]"
                        );
                    } else {
                        println!(
                            "agy-tg-rs init — 首次安装交互式初始化引导向导\n\n\
                             USAGE:\n  agy-tg-rs init [--dir <install_dir>]"
                        );
                    }
                    std::process::exit(0);
                }
                other => anyhow::bail!("unknown argument: {other}"),
            }
        }
        return Ok(if is_add {
            CliCommand::AddBot { install_dir }
        } else {
            CliCommand::Init { install_dir }
        });
    }

    let mut config_path = PathBuf::from("config.toml");
    let mut env_file = None;
    let mut check_only = false;

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--config" | "-c" => {
                config_path = PathBuf::from(iter.next().context("missing value for --config")?);
            }
            "--env-file" | "-e" => {
                env_file = Some(PathBuf::from(iter.next().context("missing value for --env-file")?));
            }
            "--check" => {
                check_only = true;
            }
            "--help" | "-h" => {
                println!(
                    "agy-tg-rs — Lightweight multi-bot Rust Telegram bridge for Antigravity CLI\n\n\
                     USAGE:\n  agy-tg-rs init [--dir <install_dir>]              First-time interactive setup wizard\n  \
                     agy-tg-rs add-bot [--dir <install_dir>]           Add another Telegram bot to existing config\n  \
                     agy-tg-rs [--config <path>] [--env-file <path>] [--check]"
                );
                std::process::exit(0);
            }
            other => anyhow::bail!("unknown argument: {other}"),
        }
    }

    Ok(CliCommand::Run {
        config_path,
        env_file,
        check_only,
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = parse_cli()?;
    let (config_path, env_file, check_only) = match cli {
        CliCommand::Init { install_dir } => {
            return init::run_init_wizard(install_dir).await;
        }
        CliCommand::AddBot { install_dir } => {
            return init::run_add_bot_wizard(install_dir).await;
        }
        CliCommand::Run {
            config_path,
            env_file,
            check_only,
        } => (config_path, env_file, check_only),
    };

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    if !config_path.exists() {
        anyhow::bail!(
            "未找到配置文件 {}。\n如果是首次安装，请先运行 `agy-tg-rs init` 进入交互式引导配置。",
            config_path.display()
        );
    }
    let resolved = ResolvedConfig::load(&config_path, env_file.as_deref())?;

    tracing::info!(
        bots = resolved.bots.len(),
        global_max_concurrency = resolved.defaults.global_max_concurrency,
        agy_bin = %resolved.defaults.agy_bin.display(),
        "loaded agy-tg-rs configuration"
    );

    if check_only {
        for b in &resolved.bots {
            tracing::info!(
                id = %b.id,
                name = %b.name,
                users = ?b.allowed_user_ids,
                hide_keyboard = b.hide_main_keyboard,
                model = %b.default_model,
                "bot validated OK"
            );
        }
        println!("CONFIG CHECK OK ({} bots)", resolved.bots.len());
        return Ok(());
    }

    // Kernel-level flock single-instance lock (auto-released on crash/exit)
    if let Some(parent) = resolved.defaults.lock_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let lock_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&resolved.defaults.lock_file)
        .with_context(|| format!("failed opening lock file {}", resolved.defaults.lock_file.display()))?;
    lock_file
        .try_lock_exclusive()
        .with_context(|| format!("another agy-tg-rs instance already holds {}", resolved.defaults.lock_file.display()))?;

    let defaults = Arc::new(resolved.defaults);
    let global_sem = Arc::new(Semaphore::new(defaults.global_max_concurrency.max(1)));
    let shutdown = CancellationToken::new();

    let mut handles = Vec::new();
    for bot_cfg in resolved.bots {
        let rt = BotRuntime::new(defaults.clone(), bot_cfg, global_sem.clone())?;
        let token = shutdown.clone();
        handles.push(tokio::spawn(async move {
            rt.run_forever(token).await;
        }));
    }

    // Graceful shutdown on Ctrl+C or SIGTERM
    let shutdown_sig = shutdown.clone();
    tokio::spawn(async move {
        #[cfg(unix)]
        {
            let mut sigterm =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("install SIGTERM handler");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = sigterm.recv() => {}
            }
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
        tracing::info!("received shutdown signal, stopping all bots...");
        shutdown_sig.cancel();
    });

    for h in handles {
        let _ = h.await;
    }

    let _ = lock_file.unlock();
    tracing::info!("agy-tg-rs exited cleanly");
    Ok(())
}
