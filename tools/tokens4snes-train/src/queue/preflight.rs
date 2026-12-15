use std::fmt;
use std::io::{ErrorKind, Read};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(super) struct Requirements {
    ram_mib: Option<u64>,
    commit_mib: Option<u64>,
    vram_mib: Option<u64>,
    gpu: Option<u32>,
    server: Option<(SocketAddr, bool)>,
}

impl fmt::Display for Requirements {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for threshold in [
            self.ram_mib,
            self.commit_mib,
            self.vram_mib,
            self.gpu.map(u64::from),
        ] {
            match threshold {
                Some(value) => write!(out, "{value}\t")?,
                None => out.write_str("-\t")?,
            }
        }
        match self.server {
            Some((addr, listening)) => write!(
                out,
                "{}\t{addr}",
                if listening { "listening" } else { "refused" }
            ),
            None => out.write_str("-\t-"),
        }
    }
}

impl Requirements {
    pub(super) fn parse<'a>(flags: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let mut flags = flags.into_iter();
        let mut requirements = Self::default();
        while let Some(flag) = flags.next() {
            let value = flags
                .next()
                .ok_or_else(|| format!("{flag} needs a value"))?;
            match flag {
                "--min-ram-mib" => set(&mut requirements.ram_mib, minimum(value, flag)?, flag)?,
                "--min-commit-mib" => {
                    set(&mut requirements.commit_mib, minimum(value, flag)?, flag)?
                }
                "--min-vram-mib" => set(&mut requirements.vram_mib, minimum(value, flag)?, flag)?,
                "--gpu" => {
                    let gpu = decimal(value).ok_or("--gpu needs a physical NVIDIA GPU index")?;
                    set(&mut requirements.gpu, gpu, flag)?;
                }
                "--require-server" | "--require-idle-server" => {
                    let addr: SocketAddr = value
                        .parse()
                        .map_err(|_| format!("{flag} needs a numeric loopback socket address"))?;
                    if !addr.ip().is_loopback() || addr.port() == 0 {
                        return Err(format!("{flag} needs a loopback address and nonzero port"));
                    }
                    set(
                        &mut requirements.server,
                        (addr, flag == "--require-server"),
                        flag,
                    )?;
                }
                _ => return Err(format!("unknown queue preflight flag {flag}")),
            }
        }
        if requirements.vram_mib.is_some() != requirements.gpu.is_some() {
            return Err("--min-vram-mib and --gpu must be supplied together".into());
        }
        Ok(requirements)
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if self.ram_mib.is_some() || self.commit_mib.is_some() {
            let (ram, commit) = memory_mib()?;
            check_minimum("available RAM", ram, self.ram_mib)?;
            check_minimum("commit headroom", commit, self.commit_mib)?;
        }
        if let Some(gpu) = self.gpu {
            check_minimum(
                &format!("free VRAM on GPU {gpu}"),
                vram_mib(gpu)?,
                self.vram_mib,
            )?;
        }
        if let Some((addr, listening)) = self.server {
            check_server(addr, listening)?;
        }
        Ok(())
    }
}

fn set<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!(
            "duplicate or conflicting queue preflight flag {flag}"
        ));
    }
    *slot = Some(value);
    Ok(())
}

fn decimal<T: std::str::FromStr>(text: &str) -> Option<T> {
    if !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

fn minimum(text: &str, flag: &str) -> Result<u64, String> {
    decimal(text)
        .filter(|&value| value > 0)
        .ok_or_else(|| format!("{flag} needs a positive integer in MiB"))
}

fn check_minimum(label: &str, actual: u64, minimum: Option<u64>) -> Result<(), String> {
    if let Some(minimum) = minimum
        && actual < minimum
    {
        return Err(format!(
            "{label} {actual} MiB, requires at least {minimum} MiB"
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn memory_mib() -> Result<(u64, u64), String> {
    #[repr(C)]
    struct MemoryStatus {
        size: u32,
        load: u32,
        total_physical: u64,
        available_physical: u64,
        commit_limit: u64,
        available_commit: u64,
        total_virtual: u64,
        available_virtual: u64,
        extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    }

    let mut status = MemoryStatus {
        size: std::mem::size_of::<MemoryStatus>() as u32,
        load: 0,
        total_physical: 0,
        available_physical: 0,
        commit_limit: 0,
        available_commit: 0,
        total_virtual: 0,
        available_virtual: 0,
        extended_virtual: 0,
    };
    // The initialized C-layout structure has the expected size and lives through the call.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(format!(
            "read Windows memory status: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok((
        status.available_physical >> 20,
        status.available_commit >> 20,
    ))
}

#[cfg(target_os = "linux")]
fn memory_mib() -> Result<(u64, u64), String> {
    let info =
        std::fs::read_to_string("/proc/meminfo").map_err(|e| format!("read /proc/meminfo: {e}"))?;
    let kib = |name: &str| {
        let missing = || format!("missing or invalid /proc/meminfo field {name}");
        let line = info
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .ok_or_else(missing)?;
        let mut fields = line.split_whitespace();
        let value = fields.next().and_then(decimal::<u64>).ok_or_else(missing)?;
        if fields.next() != Some("kB") || fields.next().is_some() {
            return Err(missing());
        }
        Ok(value)
    };
    let ram = kib("MemAvailable:")?;
    let commit = kib("CommitLimit:")?.saturating_sub(kib("Committed_AS:")?);
    Ok((ram >> 10, commit >> 10))
}

#[cfg(not(any(windows, target_os = "linux")))]
fn memory_mib() -> Result<(u64, u64), String> {
    Err("available RAM and commit probes require Windows or Linux".into())
}

fn nvidia_smi() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let paths = [
        std::env::var_os("SystemRoot")
            .map(|path| PathBuf::from(path).join("System32/nvidia-smi.exe")),
        std::env::var_os("ProgramFiles")
            .map(|path| PathBuf::from(path).join("NVIDIA Corporation/NVSMI/nvidia-smi.exe")),
    ];
    #[cfg(target_os = "linux")]
    let paths = ["/usr/bin/nvidia-smi", "/usr/lib/wsl/lib/nvidia-smi"]
        .map(|path| Some(PathBuf::from(path)));
    #[cfg(not(any(windows, target_os = "linux")))]
    let paths = [Some(PathBuf::from("/usr/bin/nvidia-smi"))];
    paths
        .into_iter()
        .flatten()
        .find(|path| path.is_absolute() && path.is_file())
        .ok_or_else(|| "nvidia-smi was not found in its system install locations".into())
}

fn vram_mib(gpu: u32) -> Result<u64, String> {
    let mut child = Command::new(nvidia_smi()?)
        .arg(format!("--id={gpu}"))
        .args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("start nvidia-smi for GPU {gpu}: {e}"))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(status)) => return Err(format!("nvidia-smi for GPU {gpu} failed: {status}")),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(match other {
                    Err(e) => format!("wait for nvidia-smi for GPU {gpu}: {e}"),
                    _ => format!("nvidia-smi timed out for GPU {gpu}"),
                });
            }
        }
    }
    let mut text = String::new();
    child
        .stdout
        .take()
        .expect("piped stdout")
        .take(128)
        .read_to_string(&mut text)
        .map_err(|e| format!("read nvidia-smi for GPU {gpu}: {e}"))?;
    if text.len() == 128 {
        return Err(format!("oversized nvidia-smi result for GPU {gpu}"));
    }
    decimal(text.trim()).ok_or_else(|| format!("invalid free VRAM reading for GPU {gpu}"))
}

/// Best-effort read of physical GPU model name and driver version via system `nvidia-smi`.
/// Returns `None` when `nvidia-smi` is absent, fails, or times out.
pub(crate) fn gpu_identity(gpu: u32) -> Option<(String, String)> {
    let smi = nvidia_smi().ok()?;
    let mut child = Command::new(smi)
        .arg(format!("--id={gpu}"))
        .args(["--query-gpu=name,driver_version", "--format=csv,noheader"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut text = String::new();
    child.stdout.take()?.take(512).read_to_string(&mut text).ok()?;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let (name, driver) = line.rsplit_once(',')?;
    let (name, driver) = (name.trim(), driver.trim());
    if name.is_empty() || driver.is_empty() {
        return None;
    }
    Some((name.to_string(), driver.to_string()))
}

fn check_server(addr: SocketAddr, listening: bool) -> Result<(), String> {
    match (
        listening,
        TcpStream::connect_timeout(&addr, Duration::from_secs(4)),
    ) {
        (true, Ok(_)) => Ok(()),
        (false, Err(e)) if e.kind() == ErrorKind::ConnectionRefused => Ok(()),
        (false, Ok(_)) => Err(format!("loopback server is listening at {addr}")),
        (_, Err(e)) => Err(format!(
            "cannot establish required loopback state at {addr}: {e}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_requirements_and_thresholds() {
        let valid = [
            "--min-ram-mib",
            "64",
            "--min-commit-mib",
            "32",
            "--min-vram-mib",
            "16",
            "--gpu",
            "0",
            "--require-server",
            "[::1]:8888",
        ];
        let req = Requirements::parse(valid).unwrap();
        assert_eq!(req.ram_mib, Some(64));
        assert_eq!(req.commit_mib, Some(32));
        assert_eq!(req.vram_mib, Some(16));
        assert_eq!(req.gpu, Some(0));
        assert_eq!(req.server, Some(("[::1]:8888".parse().unwrap(), true)));
        assert_eq!(req.to_string(), "64\t32\t16\t0\tlistening\t[::1]:8888");
        for invalid in [
            &["--min-ram-mib", "0"][..],
            &["--min-commit-mib", "+2"],
            &["--min-vram-mib", "2"],
            &["--gpu", "0"],
            &["--min-ram-mib", "2", "--min-ram-mib", "3"],
            &["--min-ram-mib"],
            &["--min-ram-mb", "3"],
            &["--require-server", "0.0.0.0:123"],
            &["--require-idle-server", "127.0.0.1:0"],
            &[
                "--require-server",
                "127.0.0.1:123",
                "--require-idle-server",
                "127.0.0.1:124",
            ],
        ] {
            assert!(
                Requirements::parse(invalid.iter().copied()).is_err(),
                "{invalid:?}"
            );
        }
        assert!(check_minimum("RAM", 300, Some(300)).is_ok());
        assert!(check_minimum("RAM", 299, Some(300)).is_err());
    }
}
