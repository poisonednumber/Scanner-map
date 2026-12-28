//! What this computer has. Every probe is best effort: a missing tool means
//! "no graphics card found", never an error.

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hardware {
    /// "windows" | "linux" | "macos"
    pub os: String,
    /// "x86_64" | "aarch64"
    pub arch: String,
    pub cpu: Cpu,
    pub ram_mb: u64,
    /// Best first.
    pub gpus: Vec<Gpu>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cpu {
    pub name: String,
    pub cores: usize,
    pub threads: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Gpu {
    /// "nvidia" | "amd" | "intel" | "apple" | "other"
    pub vendor: String,
    pub name: String,
    /// On Apple silicon, the share of the memory graphics may use.
    pub vram_mb: u64,
    pub driver: String,
    /// NVIDIA's generation number, e.g. 8.9; 0 when unknown.
    pub compute: f32,
}

impl Hardware {
    pub fn nvidia(&self) -> Option<&Gpu> {
        self.gpus.iter().find(|g| g.vendor == "nvidia" && g.vram_mb > 0)
    }
}

pub fn detect_hardware() -> Hardware {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let ram_mb = sys.total_memory() / 1_048_576;
    let mut gpus = nvidia();
    gpus.extend(others(ram_mb).into_iter().filter(|g| g.vendor != "nvidia" || !gpus.iter().any(|n| n.vendor == "nvidia")).collect::<Vec<_>>());
    gpus.sort_by_key(|g| std::cmp::Reverse(g.vram_mb));
    Hardware {
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        cpu: Cpu {
            name: sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
            cores: sysinfo::System::physical_core_count().unwrap_or(threads),
            threads,
        },
        ram_mb,
        gpus,
    }
}

/// Runs a small tool and returns what it printed; gives up on one that hangs.
fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::process::CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait().ok()? {
            Some(status) if status.success() => break,
            Some(_) => return None,
            None if started.elapsed() > Duration::from_secs(10) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    Some(out)
}

fn nvidia() -> Vec<Gpu> {
    let args = ["--query-gpu=name,memory.total,driver_version,compute_cap", "--format=csv,noheader,nounits"];
    ["nvidia-smi", "/usr/lib/wsl/lib/nvidia-smi"].iter().find_map(|p| run(p, &args)).map(|t| parse_nvidia(&t)).unwrap_or_default()
}

fn parse_nvidia(text: &str) -> Vec<Gpu> {
    text.lines().filter_map(|line| {
        let mut parts = line.split(',').map(str::trim);
        let name = parts.next().filter(|n| !n.is_empty())?;
        let vram_mb = parts.next()?.parse().ok()?;
        Some(Gpu {
            vendor: "nvidia".into(),
            name: name.trim_start_matches("NVIDIA ").into(),
            vram_mb,
            driver: parts.next().unwrap_or_default().into(),
            compute: parts.next().and_then(|c| c.parse().ok()).unwrap_or(0.0),
        })
    }).collect()
}

#[cfg(any(windows, test))]
fn vendor_of(name: &str) -> &'static str {
    let n = name.to_ascii_lowercase();
    if n.contains("nvidia") || n.contains("geforce") || n.contains("quadro") {
        "nvidia"
    } else if n.contains("amd") || n.contains("radeon") {
        "amd"
    } else if n.contains("intel") {
        "intel"
    } else {
        "other"
    }
}

/// The display driver's registry entries; the usual query tops out at 4 GB.
#[cfg(windows)]
fn others(_ram_mb: u64) -> Vec<Gpu> {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let path = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Ok(class) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(path) else { return vec![] };
    let mut out: Vec<Gpu> = vec![];
    for key in class.enum_keys().flatten().filter(|k| k.bytes().all(|b| b.is_ascii_digit())) {
        let Ok(card) = class.open_subkey(key) else { continue };
        let Ok(name) = card.get_value::<String, _>("DriverDesc") else { continue };
        let vram_mb = card.get_value::<u64, _>("HardwareInformation.qwMemorySize").unwrap_or(0) / 1_048_576;
        // Remote-desktop and virtual screens have no memory of their own.
        if vram_mb == 0 || out.iter().any(|g| g.name == name) {
            continue;
        }
        out.push(Gpu { vendor: vendor_of(&name).into(), vram_mb, driver: card.get_value("DriverVersion").unwrap_or_default(), name, compute: 0.0 });
    }
    out
}

#[cfg(target_os = "linux")]
fn others(_ram_mb: u64) -> Vec<Gpu> {
    let Ok(dir) = std::fs::read_dir("/sys/class/drm") else { return vec![] };
    dir.flatten().filter(|e| {
        let n = e.file_name().to_string_lossy().into_owned();
        n.starts_with("card") && !n.contains('-')
    }).filter_map(|e| {
        let read = |f: &str| std::fs::read_to_string(e.path().join("device").join(f)).ok().map(|s| s.trim().to_string());
        let (vendor, name) = match read("vendor")?.as_str() {
            "0x1002" => ("amd", "AMD graphics"),
            "0x8086" => ("intel", "Intel graphics"),
            "0x10de" => ("nvidia", "NVIDIA graphics (driver not working)"),
            _ => return None,
        };
        let vram_mb = read("mem_info_vram_total").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) / 1_048_576;
        Some(Gpu { vendor: vendor.into(), name: read("product_name").filter(|n| !n.is_empty()).unwrap_or_else(|| name.into()), vram_mb: if vendor == "nvidia" { 0 } else { vram_mb }, ..Gpu::default() })
    }).collect()
}

#[cfg(target_os = "macos")]
fn others(ram_mb: u64) -> Vec<Gpu> {
    if std::env::consts::ARCH != "aarch64" {
        return vec![];
    }
    let name = run("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"]).map(|s| s.trim().to_string()).unwrap_or_else(|| "Apple silicon".into());
    vec![Gpu { vendor: "apple".into(), name, vram_mb: ram_mb * 2 / 3, ..Gpu::default() }]
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn others(_ram_mb: u64) -> Vec<Gpu> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nvidia_and_names() {
        let g = parse_nvidia("NVIDIA GeForce RTX 5090, 32607, 621.40, 12.0\nTesla P4, 8192, 535.1, [N/A]\nbroken\n");
        assert_eq!((g.len(), g[0].name.as_str(), g[0].vram_mb, g[0].compute, g[1].compute), (2, "GeForce RTX 5090", 32607, 12.0, 0.0));
        assert_eq!((vendor_of("AMD Radeon RX 7900 XT"), vendor_of("Intel(R) Arc(TM) A770")), ("amd", "intel"));
    }

    #[test]
    fn this_computer() {
        let hw = detect_hardware();
        eprintln!("{hw:#?}");
        assert!(hw.ram_mb > 500 && hw.cpu.cores > 0 && hw.cpu.threads >= hw.cpu.cores);
    }
}
