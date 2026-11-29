//! Native minimal renderer-worker boundary candidate for a preconnected,
//! pipe-only broker bridge. This does not claim WebView/GUI compatibility.
//! Apply only in a dedicated, disposable child; no host service changes.
use std::mem::zeroed;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererFenceError {
    Unsupported,
    NotPipe,
    InheritedFdClosure,
    NoNewPrivileges,
    Filter,
}

#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xc000003e;
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xc00000b7;

const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JMP_JEQ_K: u16 = 0x15;
const BPF_RET_K: u16 = 0x06;
const RET_KILL_PROCESS: u32 = 0x80000000;
const RET_ALLOW: u32 = 0x7fff0000;
const RET_ERRNO: u32 = 0x00050000;
const FILTER_FLAG_TSYNC: libc::c_ulong = 1;

fn stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code,
        jt: 0,
        jf: 0,
        k,
    }
}
fn jump(k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter {
        code: BPF_JMP_JEQ_K,
        jt,
        jf,
        k,
    }
}

fn pipe_identity(fd: libc::c_int, direction: libc::c_int) -> Option<(libc::dev_t, libc::ino_t)> {
    // SAFETY: live descriptor and writable initialized stat structure.
    let mut st: libc::stat = unsafe { zeroed() };
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0
        || flags & libc::O_ACCMODE != direction
        || unsafe { libc::fstat(fd, &mut st) } != 0
        || st.st_mode & libc::S_IFMT != libc::S_IFIFO
    {
        return None;
    }
    Some((st.st_dev, st.st_ino))
}

/// Permanently confines the calling dedicated worker to read(0), write(1),
/// signal return and process exit. It must not be called in Core, the broker,
/// a multi-purpose process or an already untrusted renderer. The trusted
/// launcher supplies the two private bridge pipes and no untrusted code runs
/// before the fence. The caller must use raw allowed syscalls after success.
/// A failure is terminal for the worker: never run renderer code unfenced.
pub fn confine_pipe_worker() -> Result<(), RendererFenceError> {
    let input = pipe_identity(0, libc::O_RDONLY);
    let output = pipe_identity(1, libc::O_WRONLY);
    if input.is_none() || output.is_none() || input == output {
        return Err(RendererFenceError::NotPipe);
    }
    // SAFETY: close_range affects only the disposable child descriptor
    // table. No fallback that can leave a privileged inherited fd open.
    if unsafe { libc::syscall(libc::SYS_close_range, 2u32, u32::MAX, 0u32) } != 0 {
        return Err(RendererFenceError::InheritedFdClosure);
    }
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        return Err(RendererFenceError::NoNewPrivileges);
    }
    let deny = RET_ERRNO | libc::EPERM as u32;
    // seccomp_data: nr at 0, arch at 4, args[0] at 16. Require both
    // halves of the 64-bit descriptor argument on supported LE architectures.
    // x32 and other ABIs do not match the exact native syscall allowlist.
    let filter = [
        stmt(BPF_LD_W_ABS, 4),
        jump(AUDIT_ARCH, 1, 0),
        stmt(BPF_RET_K, RET_KILL_PROCESS),
        stmt(BPF_LD_W_ABS, 0),
        jump(libc::SYS_read as u32, 0, 6),
        stmt(BPF_LD_W_ABS, 20),
        jump(0, 0, 3),
        stmt(BPF_LD_W_ABS, 16),
        jump(0, 0, 1),
        stmt(BPF_RET_K, RET_ALLOW),
        stmt(BPF_RET_K, deny),
        jump(libc::SYS_write as u32, 0, 6),
        stmt(BPF_LD_W_ABS, 20),
        jump(0, 0, 3),
        stmt(BPF_LD_W_ABS, 16),
        jump(1, 0, 1),
        stmt(BPF_RET_K, RET_ALLOW),
        stmt(BPF_RET_K, deny),
        jump(libc::SYS_exit as u32, 3, 0),
        jump(libc::SYS_exit_group as u32, 2, 0),
        jump(libc::SYS_rt_sigreturn as u32, 1, 0),
        stmt(BPF_RET_K, deny),
        stmt(BPF_RET_K, RET_ALLOW),
    ];
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_ptr() as *mut _,
    };
    // SAFETY: the kernel copies the initialized bounded BPF program.
    // TSYNC prevents an unfenced sibling thread from surviving the install.
    let rc = unsafe {
        libc::syscall(
            libc::SYS_seccomp,
            libc::SECCOMP_SET_MODE_FILTER,
            FILTER_FLAG_TSYNC,
            &program,
        )
    };
    if rc != 0 {
        return Err(RendererFenceError::Filter);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Command, Stdio};

    #[test]
    fn confined_child_helper() {
        if std::env::var_os("PRIME_PM0_RENDERER_FENCE_HELPER").is_none() {
            return;
        }
        // Rust test harness may have printed a preamble. Use a fixed marker
        // for the actual allowed bridge receipt, then exit without returning.
        if confine_pipe_worker().is_err() {
            unsafe { libc::_exit(91) };
        }
        unsafe {
            let ready = b"PM0_FENCE_READY\n";
            if libc::syscall(libc::SYS_write, 1, ready.as_ptr(), ready.len())
                != ready.len() as libc::c_long
            {
                libc::_exit(94);
            }
            let denied =
                |result: libc::c_long| result == -1 && *libc::__errno_location() == libc::EPERM;
            let mut in_byte = 0u8;
            let read_ok = libc::syscall(libc::SYS_read, 0, &mut in_byte as *mut u8, 1usize) == 1
                && in_byte == b'Q';
            let denied_socket = denied(libc::syscall(
                libc::SYS_socket,
                libc::AF_UNIX,
                libc::SOCK_STREAM,
                0,
            ));
            let denied_connect = denied(libc::syscall(
                libc::SYS_connect,
                -1i32,
                std::ptr::null::<libc::sockaddr>(),
                0u32,
            ));
            let denied_proc = denied(libc::syscall(
                libc::SYS_openat,
                libc::AT_FDCWD,
                c"/proc/self/status".as_ptr(),
                libc::O_RDONLY,
                0,
            ));
            let denied_other_fd = denied(libc::syscall(libc::SYS_write, 2, b"X".as_ptr(), 1usize));
            let denied_ptrace = denied(libc::syscall(
                libc::SYS_ptrace,
                libc::PTRACE_TRACEME,
                0,
                0,
                0,
            ));
            if !(read_ok
                && denied_socket
                && denied_connect
                && denied_proc
                && denied_other_fd
                && denied_ptrace)
            {
                libc::_exit(92);
            }
            let receipt = b"PM0_PIPE_ONLY_FENCE_PASS\n";
            if libc::syscall(libc::SYS_write, 1, receipt.as_ptr(), receipt.len())
                != receipt.len() as libc::c_long
            {
                libc::_exit(93);
            }
            libc::_exit(0);
        }
    }

    #[test]
    fn kernel_fence_denies_direct_ipc_and_proc_but_allows_bridge() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "pm0_renderer_fence::tests::confined_child_helper",
                "--nocapture",
            ])
            .env("PRIME_PM0_RENDERER_FENCE_HELPER", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut output = String::new();
        loop {
            let mut line = String::new();
            assert_ne!(
                reader.read_line(&mut line).unwrap(),
                0,
                "worker never became ready: {output}"
            );
            output.push_str(&line);
            if line.contains("PM0_FENCE_READY") {
                break;
            }
        }
        // Actual post-fence descriptor inventory, while the child is held
        // on the allowed bridge read. No privileged inherited descriptors.
        let mut descriptors = std::fs::read_dir(format!("/proc/{}/fd", child.id()))
            .unwrap()
            .map(|e| {
                e.unwrap()
                    .file_name()
                    .to_string_lossy()
                    .parse::<u32>()
                    .unwrap()
            })
            .collect::<Vec<_>>();
        descriptors.sort_unstable();
        assert_eq!(descriptors, vec![0, 1]);
        child.stdin.take().unwrap().write_all(b"Q").unwrap();
        reader.read_to_string(&mut output).unwrap();
        let status = child.wait().unwrap();
        assert!(status.success(), "{status:?}: {output}");
        assert!(output.contains("PM0_PIPE_ONLY_FENCE_PASS"));
    }
}
