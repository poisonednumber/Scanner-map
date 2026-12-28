//! Starting with the computer: a scheduled task on Windows, systemd on Linux, launchd on macOS.

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use std::path::Path;
use std::process::Command;

#[derive(Subcommand, Clone, Copy, PartialEq)]
pub enum Action {
    /// Start now and whenever the computer does
    Install,
    /// Stop, and don't start by itself any more
    Remove,
    /// Is it set up?
    Status,
}

pub fn run(action: Action, data: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    platform::run(action, &exe, data)
}

fn command(program: &str, args: &[&str]) -> Result<String> {
    let out = Command::new(program).args(args).output().with_context(|| format!("couldn't run {program}"))?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(windows)]
mod platform {
    use super::*;
    const TASK: &str = "Scanner Map";

    /// Single quotes in PowerShell are doubled; nothing else is special inside them.
    fn quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "''"))
    }
    fn powershell(script: &str) -> Result<String> {
        command("powershell", &["-NoProfile", "-NonInteractive", "-Command", &format!("$ErrorActionPreference='Stop'; {script}")])
    }

    pub fn run(action: Action, exe: &Path, data: &Path) -> Result<()> {
        match action {
            Action::Install => {
                let args = format!("--no-browser --data \"{}\"", data.display());
                // With admin rights it starts with Windows, before anyone signs in; without, when you sign in.
                let elevated = powershell("([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)")? == "True";
                let (trigger, principal) = if elevated {
                    ("New-ScheduledTaskTrigger -AtStartup", "New-ScheduledTaskPrincipal -UserId $me -LogonType S4U -RunLevel Limited")
                } else {
                    ("New-ScheduledTaskTrigger -AtLogOn -User $me", "New-ScheduledTaskPrincipal -UserId $me -LogonType Interactive -RunLevel Limited")
                };
                // conhost --headless keeps a console window from staying open.
                let (program, args) = if elevated { (exe.display().to_string(), args) } else { ("conhost.exe".into(), format!("--headless \"{}\" {args}", exe.display())) };
                powershell(&format!(
                    "$me=[Security.Principal.WindowsIdentity]::GetCurrent().Name; $a=New-ScheduledTaskAction -Execute {} -Argument {}; $t={trigger}; $p={principal}; \
                     $s=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 10 -RestartInterval (New-TimeSpan -Minutes 1) -StartWhenAvailable; \
                     Register-ScheduledTask -TaskName {} -Action $a -Trigger $t -Principal $p -Settings $s -Force | Out-Null; Start-ScheduledTask -TaskName {}",
                    quote(&program), quote(&args), quote(TASK), quote(TASK)))?;
                println!("Scanner Map is running and will start {}.", if elevated { "with Windows" } else { "when you sign in. To start before anyone signs in, run this again as administrator" });
            }
            Action::Remove => {
                powershell(&format!("Stop-ScheduledTask -TaskName {0}; Unregister-ScheduledTask -TaskName {0} -Confirm:$false", quote(TASK)))?;
                println!("Scanner Map won't start by itself any more.");
            }
            Action::Status => println!("{}", powershell(&format!("(Get-ScheduledTask -TaskName {} -ErrorAction SilentlyContinue).State", quote(TASK))).ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "Not set up".into())),
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::path::PathBuf;

    /// As root, a system service; otherwise one of the user's own, which keeps running after signing out.
    pub fn run(action: Action, exe: &Path, data: &Path) -> Result<()> {
        let root = command("id", &["-u"])? == "0";
        let ctl = |args: &[&str]| -> Result<String> {
            let mut all = if root { vec![] } else { vec!["--user"] };
            all.extend(args);
            command("systemctl", &all)
        };
        let unit: PathBuf = if root { "/etc/systemd/system/scanner-map.service".into() } else { PathBuf::from(std::env::var("HOME")?).join(".config/systemd/user/scanner-map.service") };
        match action {
            Action::Install => {
                let user = if root { std::env::var("SUDO_USER").map(|u| format!("User={u}\n")).unwrap_or_default() } else { String::new() };
                // systemd reads % as a placeholder.
                let q = |p: &Path| p.display().to_string().replace('%', "%%").replace('"', "\\\"");
                std::fs::create_dir_all(unit.parent().context("no folder for the service")?)?;
                std::fs::write(&unit, format!("[Unit]\nDescription=Scanner Map\nWants=network-online.target\nAfter=network-online.target\n\n[Service]\nExecStart=\"{}\" --no-browser --data \"{}\"\n{user}Restart=on-failure\nRestartSec=10\nTimeoutStopSec=40\nNoNewPrivileges=true\n\n[Install]\nWantedBy={}\n",
                    q(exe), q(data), if root { "multi-user.target" } else { "default.target" }))?;
                ctl(&["daemon-reload"])?;
                ctl(&["enable", "--now", "scanner-map"])?;
                if !root && command("loginctl", &["enable-linger"]).is_err() {
                    println!("To keep it running after you sign out: sudo loginctl enable-linger $USER");
                }
                println!("Scanner Map is running and will start with the computer.");
            }
            Action::Remove => {
                ctl(&["disable", "--now", "scanner-map"])?;
                std::fs::remove_file(&unit)?;
                ctl(&["daemon-reload"])?;
                println!("Scanner Map won't start by itself any more.");
            }
            Action::Status => println!("{}", ctl(&["is-active", "scanner-map"]).unwrap_or_else(|_| "Not running".into())),
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::path::PathBuf;
    const LABEL: &str = "com.scannermap.app";

    pub fn run(action: Action, exe: &Path, data: &Path) -> Result<()> {
        let plist = PathBuf::from(std::env::var("HOME")?).join(format!("Library/LaunchAgents/{LABEL}.plist"));
        let file = plist.display().to_string();
        let x = |p: &Path| p.display().to_string().replace('&', "&amp;").replace('<', "&lt;");
        match action {
            Action::Install => {
                std::fs::create_dir_all(plist.parent().context("no folder for the service")?)?;
                std::fs::write(&plist, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{LABEL}</string><key>ProgramArguments</key><array><string>{}</string><string>--no-browser</string><string>--data</string><string>{}</string></array><key>RunAtLoad</key><true/><key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict></dict></plist>\n", x(exe), x(data)))?;
                let _ = command("launchctl", &["unload", &file]);
                command("launchctl", &["load", "-w", &file])?;
                println!("Scanner Map is running and will start when you sign in.");
            }
            Action::Remove => {
                command("launchctl", &["unload", "-w", &file])?;
                std::fs::remove_file(&plist)?;
                println!("Scanner Map won't start by itself any more.");
            }
            Action::Status => println!("{}", if command("launchctl", &["list", LABEL]).is_ok() { "Running" } else { "Not set up" }),
        }
        Ok(())
    }
}
