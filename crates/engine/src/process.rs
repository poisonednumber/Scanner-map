//! Child processes that never outlive Scanner Map.

use anyhow::{Context, Result};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Stdio;
use tokio::process::{Child, Command};

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Starts `program` with its output going to `log`.
pub(crate) fn spawn(program: &Path, args: &[String], log: &Path, group: &Group, env: &[(&str, &str)]) -> Result<Child> {
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if log.exists() {
        let _ = std::fs::rename(log, log.with_extension("old.log"));
    }
    // Append mode, so the file can be emptied while the engine writes to it.
    let out = OpenOptions::new().create(true).append(true).open(log).context("couldn't open the engine's log")?;
    let folder = program.parent().unwrap_or(Path::new("."));
    let mut command = Command::new(program);
    command.args(args).current_dir(folder).stdin(Stdio::null()).stderr(out.try_clone()?).stdout(out).envs(env.iter().copied()).kill_on_drop(true);
    // NVIDIA's driver prepares an engine for the card once, which can take half a minute. Kept with
    // the engines, because a service account may have no folder of its own to keep it in.
    if let Some(engines) = log.parent().and_then(Path::parent) {
        command.env("CUDA_CACHE_PATH", engines.join("cache")).env("CUDA_CACHE_MAXSIZE", "4294967296");
    }
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    #[cfg(target_os = "linux")]
    command.env("LD_LIBRARY_PATH", folder);
    let child = command.spawn().with_context(|| format!("couldn't start {}", program.display()))?;
    group.add(&child);
    Ok(child)
}

/// Once a model is on the graphics card, Windows still counts the whole file it was read from as memory in use.
/// This lets go of it; whatever is needed again comes back by itself.
#[cfg(windows)]
pub(crate) fn release_memory(child: &Child) {
    if let Some(handle) = child.raw_handle() {
        // SAFETY: the handle is open for the length of the call.
        if unsafe { windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet(handle) } == 0 {
            tracing::debug!("couldn't release an engine's memory: {}", std::io::Error::last_os_error());
        }
    }
}
#[cfg(not(windows))]
pub(crate) fn release_memory(_child: &Child) {}

/// The end of a log, for error messages.
pub(crate) fn tail(log: &Path, bytes: u64) -> String {
    let read = || -> std::io::Result<String> {
        let mut f = File::open(log)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(bytes)))?;
        let mut data = vec![];
        f.read_to_end(&mut data)?;
        Ok(String::from_utf8_lossy(&data).into_owned())
    };
    read().unwrap_or_default()
}

/// Empties a log that has grown past `max` bytes.
pub(crate) fn trim(log: &Path, max: u64) {
    if std::fs::metadata(log).is_ok_and(|m| m.len() > max)
        && let Ok(f) = OpenOptions::new().write(true).open(log)
    {
        let _ = f.set_len(0);
    }
}

/// Ends engines of ours left behind by a crash: run from our folder, with no living parent.
/// Windows does this by itself through the job object.
pub(crate) fn end_orphans(bin: &Path) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(bin) = bin.canonicalize() else { return };
    let mut sys = System::new();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
    for p in sys.processes().values() {
        let ours = p.exe().and_then(|e| e.canonicalize().ok()).is_some_and(|e| e.starts_with(&bin));
        let orphan = p.parent().is_none_or(|id| id.as_u32() == 1 || sys.process(id).is_none());
        if ours && orphan {
            tracing::info!("ending a leftover engine (process {})", p.pid());
            p.kill();
        }
    }
}

/// On Windows, a job object: when this program ends for any reason, so do its engines.
#[cfg(windows)]
pub(crate) struct Group(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl Group {
    pub(crate) fn new() -> Option<Self> {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        };
        // SAFETY: plain system calls; the new handle is owned here and the struct outlives the call.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }
            let job = Self(OwnedHandle::from_raw_handle(handle));
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(job.0.as_raw_handle(), JobObjectExtendedLimitInformation, (&raw const info).cast(), size_of_val(&info) as u32);
            (ok != 0).then_some(job)
        }
    }
    fn add(&self, child: &Child) {
        use std::os::windows::io::AsRawHandle;
        if let Some(handle) = child.raw_handle() {
            // SAFETY: both handles are open for the length of the call.
            unsafe { windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(self.0.as_raw_handle(), handle) };
        }
    }
}

#[cfg(not(windows))]
pub(crate) struct Group;

#[cfg(not(windows))]
impl Group {
    pub(crate) fn new() -> Option<Self> {
        Some(Self)
    }
    fn add(&self, _child: &Child) {}
}
