//! Scanner Map: one program that hears, reads, maps and tracks radio traffic.

mod alerts;
mod clock;
mod console;
mod demo;
mod launcher;
mod logging;
mod notify;
mod pipeline;
mod run;
mod service;
mod sources;
mod store;
mod upkeep;
mod v2;
mod v2_board;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use sm_core::{ConfigStore, Db};
use sm_server::moving;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(name = "scanner-map", version, about = "Scanner Map. Run it without anything after it to start.")]
struct Cli {
    /// Where calls and settings are kept
    #[arg(long, global = true, env = "SCANNER_MAP_DATA", value_name = "FOLDER")]
    data: Option<PathBuf>,
    /// Web port for this run (saved in Settings otherwise)
    #[arg(long, global = true, env = "SCANNER_MAP_PORT")]
    port: Option<u16>,
    /// Don't open the browser
    #[arg(long, global = true)]
    no_browser: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start with the computer, or stop doing so
    Service {
        #[command(subcommand)]
        action: service::Action,
    },
    /// Try it with made-up calls; nothing you have is touched
    Demo,
    /// Bring over calls, talkgroups, keys and settings from Scanner Map 1.x or 2.0
    #[command(name = "import", alias = "import-v2")]
    ImportV2 { folder: PathBuf },
    /// Set a new password for an account, creating an admin when there's none by that name
    ResetPassword { username: String },
    /// Save calls, settings and keys in one .zip file while everything keeps running (a .db file gets the calls alone)
    Backup {
        to: PathBuf,
        /// Put the recordings in it as well
        #[arg(long)]
        audio: bool,
    },
    /// Put a backup in place of what is here, which is kept beside it. Stop Scanner Map first
    Restore { file: PathBuf },
    /// The program itself, kept alive by the launcher
    #[command(hide = true)]
    Work {
        #[arg(long)]
        demo: bool,
    },
}

pub struct Options {
    pub data: PathBuf,
    pub port: Option<u16>,
    pub open_browser: bool,
    pub demo: bool,
}

fn main() {
    if let Err(e) = start(Cli::parse()) {
        eprintln!("\nScanner Map stopped: {e:#}");
        std::process::exit(1);
    }
}

fn start(cli: Cli) -> Result<()> {
    let mut data = cli.data.clone().map_or_else(default_data, Ok)?;
    let demo = matches!(cli.command, Some(Command::Demo | Command::Work { demo: true }));
    if demo && cli.data.is_none() {
        data = data.with_file_name(format!("{} demo", data.file_name().unwrap_or_default().to_string_lossy()));
    }
    let options = Options { data: std::path::absolute(&data)?, port: cli.port, open_browser: !cli.no_browser, demo };
    match cli.command {
        None | Some(Command::Demo) => launcher::run(&options),
        Some(Command::Work { .. }) => {
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
            let ended = rt.block_on(run::run(options));
            // Dropping it would wait for every blocking job, however long: asking a Mac about its graphics can take a while.
            rt.shutdown_timeout(std::time::Duration::from_secs(5));
            ended
        }
        Some(Command::Service { action }) => service::run(action, &options.data),
        Some(Command::ImportV2 { folder }) => {
            let (cfg, db) = open(&options.data)?;
            println!("\n{}\nStart Scanner Map to finish setting up.", v2::import(&cfg, &db, &folder, &|done, what| tell(done, &what))?);
            Ok(())
        }
        Some(Command::ResetPassword { username }) => reset_password(&open(&options.data)?.1, &username),
        Some(Command::Backup { to, audio }) => {
            if to.exists() {
                bail!("{} exists already", to.display());
            }
            let (cfg, db) = open(&options.data)?;
            if to.extension().is_some_and(|e| e.eq_ignore_ascii_case("db")) {
                db.backup_to(&to)?;
            } else {
                // Reading the recordings needs a runtime around it.
                let rt = tokio::runtime::Runtime::new()?;
                let _inside = rt.enter();
                moving::write(&cfg, &db, moving::Parts { audio, ..Default::default() }, &std::path::absolute(&to)?, &tell)?;
            }
            println!("\nSaved to {}. Keep it private: it can hold passwords and keys.", to.display());
            Ok(())
        }
        Some(Command::Restore { file }) => {
            std::fs::create_dir_all(&options.data)?;
            let _only = run::lock(&options.data)?;
            let (cfg, db) = open(&options.data)?;
            let (m, before) = moving::restore_now(cfg, db, &file, &tell)?;
            println!("\nRestored a backup with {} calls.", m.calls);
            if let Some(b) = before {
                println!("What was here before is in {}", b.display());
            }
            println!("Start Scanner Map and sign in to finish.");
            Ok(())
        }
    }
}

fn tell(done: f32, what: &str) {
    use std::io::Write;
    print!("\r{:3.0}%  {what}   ", done * 100.0);
    let _ = std::io::stdout().flush();
}

pub fn open(data: &Path) -> Result<(ConfigStore, Db)> {
    let cfg = ConfigStore::open(data)?;
    let db = Db::open(&data.join("scanner-map.db"))?;
    Ok((cfg, db))
}

/// A `data` folder beside the program wins, which makes a copy on a USB stick work.
fn default_data() -> Result<PathBuf> {
    if let Some(beside) = std::env::current_exe()?.parent().map(|p| p.join("data")).filter(|d| d.is_dir()) {
        return Ok(beside);
    }
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let home = || var("HOME").context("HOME isn't set; use --data to say where to keep things");
    if cfg!(windows) {
        Ok(var("LOCALAPPDATA").context("LOCALAPPDATA isn't set; use --data to say where to keep things")?.join("Scanner Map"))
    } else if cfg!(target_os = "macos") {
        Ok(home()?.join("Library/Application Support/Scanner Map"))
    } else if let Some(d) = var("XDG_DATA_HOME") {
        Ok(d.join("scanner-map"))
    } else {
        Ok(home()?.join(".local/share/scanner-map"))
    }
}

/// Reads the password from the keyboard rather than the command line, where it would stay in the history.
fn reset_password(db: &Db, username: &str) -> Result<()> {
    println!("New password for {username} (at least 8 characters):");
    let mut password = String::new();
    std::io::stdin().read_line(&mut password)?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.chars().count() < 8 {
        bail!("that's shorter than 8 characters");
    }
    let hash = sm_server::hash_password(password)?;
    db.write(|tx| {
        tx.execute("INSERT INTO users(username,password_hash,role,created_at) VALUES(?1,?2,'admin',?3) ON CONFLICT(username) DO UPDATE SET password_hash=excluded.password_hash", rusqlite::params![username, hash, sm_core::now_ms()])?;
        tx.execute("DELETE FROM sessions WHERE user_id=(SELECT id FROM users WHERE username=?1)", [username])?;
        Ok(())
    })?;
    println!("Done. Sign in with the new password.");
    Ok(())
}
