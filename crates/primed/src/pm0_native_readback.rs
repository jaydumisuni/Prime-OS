//! Linux/systemd activation observation, never mutation authority.
//! Trusted Core selects the bus/manager, exact unit and expected invocation
//! from its admitted launch record. No arbitrary renderer command or path.
use prime_contracts::{
    NativeCpuQuota, NativeDeviceIo, NativeLocalCeiling, NativeResourceSample, NativeValue,
};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use uuid::Uuid;

const MAX_SHOW: usize = 8192;
const PID_FS_MAGIC: libc::c_long = 0x50494446;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadbackError {
    Invalid,
    Unavailable,
    Changed,
    Timeout,
    Unsupported,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagerScope {
    System,
    User,
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Activation {
    unit: String,
    invocation: Uuid,
    cgroup: String,
    pid: u32,
    start_usec: u64,
}

fn valid_unit(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && s.ends_with(".service")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}
fn valid_cgroup(s: &str) -> bool {
    s.starts_with('/')
        && s.len() <= 4096
        && s.len() > 1
        && s[1..]
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != ".." && !p.chars().any(char::is_control))
}
fn decimal(s: &str) -> Option<u64> {
    if s.is_empty()
        || s.len() > 20
        || !s.bytes().all(|b| b.is_ascii_digit())
        || (s.len() > 1 && s.starts_with('0'))
    {
        return None;
    }
    s.parse().ok()
}
fn parse_show(bytes: &[u8], unit: &str) -> Result<Activation, ReadbackError> {
    use ReadbackError::*;
    if bytes.len() > MAX_SHOW || !valid_unit(unit) {
        return Err(Invalid);
    }
    let raw = std::str::from_utf8(bytes).map_err(|_| Invalid)?;
    let mut fields = std::collections::BTreeMap::new();
    for l in raw.lines() {
        let (k, v) = l.split_once('=').ok_or(Invalid)?;
        if !matches!(
            k,
            "Id" | "LoadState"
                | "ActiveState"
                | "SubState"
                | "InvocationID"
                | "ControlGroup"
                | "MainPID"
                | "ExecMainStartTimestampMonotonic"
        ) || fields.insert(k, v).is_some()
        {
            return Err(Invalid);
        }
    }
    if fields.len() != 8 {
        return Err(Invalid);
    }
    let get = |k: &str| fields.get(k).copied().ok_or(Invalid);
    if get("Id")? != unit
        || get("LoadState")? != "loaded"
        || get("ActiveState")? != "active"
        || get("SubState")? != "running"
    {
        return Err(Unavailable);
    }
    let raw_id = get("InvocationID")?;
    let invocation = Uuid::parse_str(raw_id).map_err(|_| Invalid)?;
    if invocation.is_nil() || invocation.simple().to_string() != raw_id {
        return Err(Invalid);
    }
    let cgroup = get("ControlGroup")?;
    if !valid_cgroup(cgroup) {
        return Err(Invalid);
    }
    let pid = decimal(get("MainPID")?)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v > 0 && *v <= i32::MAX as u32)
        .ok_or(Invalid)?;
    let start_usec = decimal(get("ExecMainStartTimestampMonotonic")?)
        .filter(|v| *v > 0)
        .ok_or(Invalid)?;
    Ok(Activation {
        unit: unit.into(),
        invocation,
        cgroup: cgroup.into(),
        pid,
        start_usec,
    })
}

// Fixed systemctl argv, bounded nonblocking stdout and monotonic deadline.
// The child is always reaped, including when parsing or collection fails.
fn show(scope: ManagerScope, unit: &str) -> Result<Activation, ReadbackError> {
    use ReadbackError::*;
    if !valid_unit(unit) {
        return Err(Invalid);
    }
    let mut child = Command::new("/usr/bin/systemctl")
        .args([
            match scope {
                ManagerScope::System => "--system",
                ManagerScope::User => "--user",
            },
            "--no-pager",
            "--no-ask-password",
            "show",
            "-p",
            "Id",
            "-p",
            "LoadState",
            "-p",
            "ActiveState",
            "-p",
            "SubState",
            "-p",
            "InvocationID",
            "-p",
            "ControlGroup",
            "-p",
            "MainPID",
            "-p",
            "ExecMainStartTimestampMonotonic",
            "--",
            unit,
        ])
        .env("LC_ALL", "C")
        .env("SYSTEMD_PAGER", "cat")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Unavailable)?;
    let result = (|| {
        let mut out = child.stdout.take().ok_or(Unavailable)?;
        let fd = out.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(Unavailable);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut bytes = Vec::new();
        let mut buf = [0u8; 1024];
        let mut eof = false;
        loop {
            if Instant::now() >= deadline {
                return Err(Timeout);
            }
            if !eof {
                match out.read(&mut buf) {
                    Ok(0) => eof = true,
                    Ok(n) => {
                        if bytes.len() + n > MAX_SHOW {
                            return Err(Invalid);
                        }
                        bytes.extend_from_slice(&buf[..n]);
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => return Err(Unavailable),
                }
            }
            if let Some(status) = child.try_wait().map_err(|_| Unavailable)? {
                if !status.success() {
                    return Err(Unavailable);
                }
                if eof {
                    return parse_show(&bytes, unit);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    })();
    if result.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}

fn bounded_file(path: &Path, max: usize) -> Result<Vec<u8>, ReadbackError> {
    let mut raw = Vec::new();
    File::open(path)
        .map_err(|_| ReadbackError::Unavailable)?
        .take((max + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| ReadbackError::Unavailable)?;
    if raw.len() > max {
        return Err(ReadbackError::Invalid);
    }
    Ok(raw)
}
fn proc_cgroup(raw: &[u8]) -> Result<&str, ReadbackError> {
    let s = std::str::from_utf8(raw).map_err(|_| ReadbackError::Invalid)?;
    let mut lines = s.lines();
    let group = lines
        .next()
        .and_then(|l| l.strip_prefix("0::"))
        .ok_or(ReadbackError::Unsupported)?;
    if lines.next().is_some() || !valid_cgroup(group) {
        return Err(ReadbackError::Unsupported);
    }
    Ok(group)
}
fn proc_start(raw: &[u8]) -> Result<u64, ReadbackError> {
    // comm may contain spaces, parentheses and non-UTF8. Last ')' terminates
    // the comm field; remaining fields are kernel ASCII. Field 22=starttime.
    let end = raw
        .iter()
        .rposition(|b| *b == b')')
        .ok_or(ReadbackError::Invalid)?;
    let tail = std::str::from_utf8(&raw[end + 1..]).map_err(|_| ReadbackError::Invalid)?;
    tail.split_ascii_whitespace()
        .nth(19)
        .and_then(decimal)
        .filter(|v| *v > 0)
        .ok_or(ReadbackError::Invalid)
}
fn pin(pid: u32) -> Result<OwnedFd, ReadbackError> {
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0u32) };
    if fd < 0 {
        return Err(ReadbackError::Unavailable);
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) };
    identity(&fd)?;
    Ok(fd)
}
fn identity(fd: &OwnedFd) -> Result<(libc::dev_t, libc::ino_t), ReadbackError> {
    let mut fs: libc::statfs = unsafe { std::mem::zeroed() };
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatfs(fd.as_raw_fd(), &mut fs) } != 0
        || fs.f_type != PID_FS_MAGIC
        || unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0
    {
        return Err(ReadbackError::Unsupported);
    }
    Ok((st.st_dev, st.st_ino))
}
fn alive(fd: &OwnedFd) -> bool {
    let mut p = libc::pollfd {
        fd: fd.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    unsafe { libc::poll(&mut p, 1, 0) == 0 }
}
fn cgroup_handle(path: &str) -> Result<File, ReadbackError> {
    let p = Path::new("/sys/fs/cgroup").join(&path[1..]);
    let fd = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(p)
        .map_err(|_| ReadbackError::Unavailable)?;
    let mut f: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstatfs(fd.as_raw_fd(), &mut f) } != 0 || f.f_type != 0x63677270 {
        return Err(ReadbackError::Unsupported);
    }
    Ok(fd)
}
fn cgroup_identity(fd: &File) -> Result<(u64, u64), ReadbackError> {
    let m = fd.metadata().map_err(|_| ReadbackError::Unavailable)?;
    if !m.is_dir() || m.nlink() == 0 {
        return Err(ReadbackError::Changed);
    }
    Ok((m.dev(), m.ino()))
}

/// An observed activation retains a kernel process handle in Core only.
/// Not serialized, no action method; cannot independently prove admission,
/// executable identity, policy enforcement or complete workload membership.
pub struct NativeActivationReadback {
    scope: ManagerScope,
    observed: Activation,
    pidfd: OwnedFd,
    process_start_ticks: u64,
    cgroup_object: File,
    incarnation: Uuid,
}
impl NativeActivationReadback {
    pub fn capture(
        scope: ManagerScope,
        unit: &str,
        expected_invocation: Uuid,
    ) -> Result<Self, ReadbackError> {
        let first = show(scope, unit)?;
        if expected_invocation.is_nil() || first.invocation != expected_invocation {
            return Err(ReadbackError::Changed);
        }
        let pidfd = pin(first.pid)?;
        let proc = std::path::PathBuf::from(format!("/proc/{}", first.pid));
        let start = proc_start(&bounded_file(&proc.join("stat"), 8192)?)?;
        let cg = bounded_file(&proc.join("cgroup"), 8192)?;
        if proc_cgroup(&cg)? != first.cgroup {
            return Err(ReadbackError::Changed);
        }
        let group = cgroup_handle(&first.cgroup)?;
        if show(scope, unit)? != first || !alive(&pidfd) {
            return Err(ReadbackError::Changed);
        }
        let current = pin(first.pid)?;
        if identity(&current)? != identity(&pidfd)?
            || !alive(&pidfd)
            || proc_cgroup(&bounded_file(&proc.join("cgroup"), 8192)?)? != first.cgroup
            || cgroup_identity(&cgroup_handle(&first.cgroup)?)? != cgroup_identity(&group)?
        {
            return Err(ReadbackError::Changed);
        }
        Ok(Self {
            scope,
            observed: first,
            pidfd,
            process_start_ticks: start,
            cgroup_object: group,
            incarnation: Uuid::now_v7(),
        })
    }
    pub fn invocation(&self) -> Uuid {
        self.observed.invocation
    }
    pub fn pid_alias(&self) -> u32 {
        self.observed.pid
    }
    pub fn start_ticks(&self) -> u64 {
        self.process_start_ticks
    }
    /// Fixed controller files below the retained cgroup descriptor. A
    /// bounded sample, not an atomic snapshot or composed enforcement proof.
    pub fn sample_resources(&self) -> Result<NativeResourceSample, ReadbackError> {
        self.recheck()?;
        let start = monotonic_ns()?;
        let group = &self.cgroup_object;
        let result = NativeResourceSample {
            invocation_id: self.observed.invocation,
            readback_incarnation: self.incarnation,
            window_start_ns: start.to_string(),
            window_end_ns: String::new(),
            cpu_usage_usec: read_value(group, c"cpu.stat", parse_cpu_usage),
            memory_bytes: read_value(group, c"memory.current", parse_counter),
            swap_bytes: read_value(group, c"memory.swap.current", parse_counter),
            task_count: read_value(group, c"pids.current", parse_counter),
            cpu_local_quota: read_value(group, c"cpu.max", parse_quota),
            memory_local_ceiling: read_value(group, c"memory.max", parse_ceiling),
            swap_local_ceiling: read_value(group, c"memory.swap.max", parse_ceiling),
            task_local_ceiling: read_value(group, c"pids.max", parse_ceiling),
            device_io: read_value(group, c"io.stat", parse_io),
        };
        let end = monotonic_ns()?;
        if end < start {
            return Err(ReadbackError::Changed);
        }
        self.recheck()?;
        Ok(NativeResourceSample {
            window_end_ns: end.to_string(),
            ..result
        })
    }

    /// Re-observe the current authority. A comparison is read-only and does
    /// not create an atomic effect fence or prove historical continuity.
    pub fn recheck(&self) -> Result<(), ReadbackError> {
        if !alive(&self.pidfd) {
            return Err(ReadbackError::Changed);
        }
        let now = Self::capture(self.scope, &self.observed.unit, self.observed.invocation)?;
        if now.observed != self.observed
            || now.process_start_ticks != self.process_start_ticks
            || cgroup_identity(&now.cgroup_object)? != cgroup_identity(&self.cgroup_object)?
            || identity(&now.pidfd)? != identity(&self.pidfd)?
            || !alive(&self.pidfd)
        {
            return Err(ReadbackError::Changed);
        }
        Ok(())
    }
}

fn monotonic_ns() -> Result<u64, ReadbackError> {
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) } != 0 {
        return Err(ReadbackError::Unavailable);
    }
    let sec = u64::try_from(t.tv_sec).map_err(|_| ReadbackError::Invalid)?;
    let ns = u64::try_from(t.tv_nsec).map_err(|_| ReadbackError::Invalid)?;
    if ns >= 1_000_000_000 {
        return Err(ReadbackError::Invalid);
    }
    sec.checked_mul(1_000_000_000)
        .and_then(|s| s.checked_add(ns))
        .ok_or(ReadbackError::Invalid)
}
fn read_value<T>(
    dir: &File,
    name: &std::ffi::CStr,
    parse: impl FnOnce(&str) -> Option<T>,
) -> NativeValue<T> {
    // SAFETY: relative fixed filename, held cgroup directory, no symlink.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        )
    };
    if fd < 0 {
        return NativeValue::Unavailable;
    }
    let file = unsafe { File::from_raw_fd(fd) };
    let mut raw = Vec::new();
    if file.take(65537).read_to_end(&mut raw).is_err() {
        return NativeValue::Unavailable;
    }
    if raw.len() > 65536 {
        return NativeValue::Invalid;
    }
    std::str::from_utf8(&raw)
        .ok()
        .and_then(parse)
        .map(NativeValue::Observed)
        .unwrap_or(NativeValue::Invalid)
}
fn parse_counter(s: &str) -> Option<String> {
    let v = s.strip_suffix('\n').unwrap_or(s);
    decimal(v).map(|v| v.to_string())
}
fn parse_ceiling(s: &str) -> Option<NativeLocalCeiling> {
    let v = s.strip_suffix('\n').unwrap_or(s);
    if v == "max" {
        Some(NativeLocalCeiling::NoLocalCeiling)
    } else {
        parse_counter(v).map(NativeLocalCeiling::Finite)
    }
}
fn parse_quota(s: &str) -> Option<NativeCpuQuota> {
    let mut words = s.split_ascii_whitespace();
    let quota = parse_ceiling(words.next()?)?;
    let period = decimal(words.next()?)?;
    if period == 0
        || words.next().is_some()
        || matches!(&quota,NativeLocalCeiling::Finite(v) if v=="0")
    {
        return None;
    }
    Some(NativeCpuQuota {
        quota_usec: quota,
        period_usec: period.to_string(),
    })
}
fn parse_cpu_usage(s: &str) -> Option<String> {
    let mut usage = None;
    let mut seen = std::collections::BTreeSet::new();
    for line in s.lines() {
        let mut w = line.split_ascii_whitespace();
        let k = w.next()?;
        let v = decimal(w.next()?)?;
        if w.next().is_some() || !seen.insert(k) {
            return None;
        }
        if k == "usage_usec" {
            usage = Some(v.to_string());
        }
    }
    usage
}
fn parse_io(s: &str) -> Option<Vec<NativeDeviceIo>> {
    let mut out = Vec::new();
    let mut devices = std::collections::BTreeSet::new();
    for line in s.lines() {
        if out.len() >= 256 {
            return None;
        }
        let mut w = line.split_ascii_whitespace();
        let (major, minor) = w.next()?.split_once(':')?;
        let major = u32::try_from(decimal(major)?).ok()?;
        let minor = u32::try_from(decimal(minor)?).ok()?;
        if !devices.insert((major, minor)) {
            return None;
        }
        let mut fields = std::collections::BTreeMap::new();
        for pair in w {
            let (k, v) = pair.split_once('=')?;
            if fields.insert(k, decimal(v)?).is_some() {
                return None;
            }
        }
        out.push(NativeDeviceIo {
            major,
            minor,
            read_bytes: fields.get("rbytes")?.to_string(),
            write_bytes: fields.get("wbytes")?.to_string(),
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strict_activation_parser_and_process_stat() {
        let s=b"Id=prime-app-test.service\nLoadState=loaded\nActiveState=active\nSubState=running\nInvocationID=00000000000000000000000000000001\nControlGroup=/user.slice/test.service\nMainPID=123\nExecMainStartTimestampMonotonic=42\n";
        let a = parse_show(s, "prime-app-test.service").unwrap();
        assert_eq!(a.pid, 123);
        let mut dup = s.to_vec();
        dup.extend_from_slice(b"MainPID=124\n");
        assert!(parse_show(&dup, "prime-app-test.service").is_err());
        assert!(parse_show(s, "other.service").is_err());
        assert!(proc_cgroup(b"0::/a/../b\n").is_err());
        assert_eq!(
            proc_cgroup(b"0::/user.slice/test.service\n").unwrap(),
            "/user.slice/test.service"
        );
        let stat = format!(
            "123 (name ) with spaces) S {} 42 0",
            vec!["0"; 18].join(" ")
        );
        assert_eq!(proc_start(stat.as_bytes()).unwrap(), 42);
    }
    #[test]
    fn exact_native_counter_parsing() {
        assert_eq!(
            parse_cpu_usage("usage_usec 9007199254740993\nuser_usec 7\n"),
            Some("9007199254740993".into())
        );
        assert!(parse_cpu_usage("usage_usec 1\nusage_usec 2\n").is_none());
        assert!(parse_counter("18446744073709551616\n").is_none());
        assert_eq!(
            parse_ceiling("max\n"),
            Some(NativeLocalCeiling::NoLocalCeiling)
        );
        assert!(parse_quota("100 0").is_none());
        assert!(parse_io("8:0 rbytes=1 wbytes=2\n8:0 rbytes=1 wbytes=2").is_none());
        assert_eq!(
            parse_io("8:0 rbytes=9007199254740993 wbytes=5 rios=1").unwrap()[0].read_bytes,
            "9007199254740993"
        );
    }
    #[test]
    fn real_user_activation_identity_and_exit() {
        // Native proof is opt-in: ordinary CI may have no user service manager.
        if std::env::var("PRIME_PM0_SYSTEMD_PROOF").as_deref() != Ok("1") {
            return;
        }
        // Unique disposable service, no existing workload is stopped.
        let unit = format!("prime-app-pm0-readback-{}.service", Uuid::now_v7().simple());
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = Command::new("/usr/bin/systemctl")
                    .args(["--user", "stop", "--", &self.0])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        let _cleanup = Cleanup(unit.clone());
        let status = Command::new("/usr/bin/systemd-run")
            .args([
                "--user",
                "--quiet",
                "--collect",
                "--service-type=exec",
                &format!("--unit={unit}"),
                "/usr/bin/sleep",
                "30",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        let a = show(ManagerScope::User, &unit).unwrap();
        assert!(matches!(
            NativeActivationReadback::capture(ManagerScope::User, &unit, Uuid::now_v7()),
            Err(ReadbackError::Changed)
        ));
        let p = NativeActivationReadback::capture(ManagerScope::User, &unit, a.invocation).unwrap();
        assert_eq!(p.pid_alias(), a.pid);
        assert!(p.start_ticks() > 0);
        assert!(p.recheck().is_ok());
        let sample = p.sample_resources().unwrap();
        assert!(matches!(sample.cpu_usage_usec, NativeValue::Observed(_)));
        assert!(matches!(sample.memory_bytes, NativeValue::Observed(_)));
        let next = p.sample_resources().unwrap();
        assert!(next.cpu_delta_usec(&sample).is_some());
        let mut reset = next.clone();
        reset.cpu_usage_usec = NativeValue::Observed("0".into());
        let mut prior = sample.clone();
        prior.cpu_usage_usec = NativeValue::Observed("1".into());
        assert!(reset.cpu_delta_usec(&prior).is_none());
        let mut other = next.clone();
        other.readback_incarnation = Uuid::now_v7();
        assert!(other.cpu_delta_usec(&sample).is_none());
        assert!(Command::new("/usr/bin/systemctl")
            .args(["--user", "stop", "--", &unit])
            .status()
            .unwrap()
            .success());
        assert!(p.recheck().is_err());
        assert!(p.sample_resources().is_err());
    }
}
