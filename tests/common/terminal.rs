use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, FromRawFd},
    os::unix::process::CommandExt,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

const TERMINAL_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Session {
    child: Child,
    master: File,
    slave: File,
    original: libc::termios,
    pub output: String,
    cursor: usize,
}

fn terminal_mode(slave: &File) -> libc::termios {
    let mut mode = std::mem::MaybeUninit::uninit();
    // The slave stays open for the session. A successful tcgetattr fills mode.
    assert_eq!(
        unsafe { libc::tcgetattr(slave.as_raw_fd(), mode.as_mut_ptr()) },
        0
    );
    unsafe { mode.assume_init() }
}

impl Session {
    pub fn start(project: &std::path::Path, args: &[&str]) -> Self {
        let mut master = -1;
        let mut slave = -1;
        let mut size = libc::winsize {
            ws_row: 40,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // openpty creates a terminal pair; ownership moves into File below.
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::addr_of_mut!(size),
                )
            },
            0
        );
        let master = unsafe { File::from_raw_fd(master) };
        let slave = unsafe { File::from_raw_fd(slave) };
        let original = terminal_mode(&slave);
        let flags = unsafe { libc::fcntl(master.as_raw_fd(), libc::F_GETFL) };
        assert!(flags >= 0);
        assert_eq!(
            unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) },
            0
        );
        // A separate session leader keeps the terminal alive until its modes
        // have been inspected, including on macOS where leader exit revokes it.
        let mut command = Command::new("/bin/sh");
        command
            .args([
                "-c",
                "\"$@\"; relship_test_status=$?; printf '\\nRELSHIP_TEST_DONE:%s\\n' \"$relship_test_status\"; IFS= read -r relship_test_ack; exit \"$relship_test_status\"",
                "relship-terminal-test",
                env!("CARGO_BIN_EXE_relship-lab"),
            ])
            .arg("--project")
            .arg(project)
            .args(args)
            .env("TERM", "xterm-256color")
            .env("NO_COLOR", "1")
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave.try_clone().unwrap()));
        // Only async-signal-safe syscalls run between fork and exec.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn().unwrap();
        Self {
            child,
            master,
            slave,
            original,
            output: String::new(),
            cursor: 0,
        }
    }

    fn read(&mut self) {
        let mut bytes = [0_u8; 16 * 1024];
        loop {
            match self.master.read(&mut bytes) {
                Ok(0) => break,
                Ok(count) => self
                    .output
                    .push_str(&String::from_utf8_lossy(&bytes[..count])),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(error) if error.raw_os_error() == Some(libc::EIO) => break,
                Err(error) => panic!("read terminal: {error}"),
            }
        }
    }

    pub fn until(&mut self, text: &str) {
        self.until_with_timeout(text, TERMINAL_TIMEOUT);
    }

    pub fn until_after_build(&mut self, text: &str) {
        self.until_with_timeout(text, Duration::from_secs(120));
    }

    fn until_with_timeout(&mut self, text: &str, timeout: Duration) {
        let start = Instant::now();
        loop {
            self.read();
            if let Some(index) = self.output[self.cursor..].find(text) {
                self.cursor += index + text.len();
                return;
            }
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "terminal exited before {text:?}: {}",
                self.output
            );
            assert!(
                start.elapsed() < timeout,
                "terminal timed out before {text:?}: {}",
                self.output
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    pub fn send(&mut self, bytes: &[u8]) {
        self.master.write_all(bytes).unwrap();
        self.master.flush().unwrap();
    }

    pub fn interrupt(&mut self) {
        // The menu is flushed before read_key switches to raw input. Until
        // then the terminal can turn Ctrl-C into a signal for the whole group.
        let start = Instant::now();
        while terminal_mode(&self.slave).c_lflag & (libc::ICANON | libc::ISIG) != 0 {
            assert!(
                self.child.try_wait().unwrap().is_none() && start.elapsed() < TERMINAL_TIMEOUT,
                "terminal did not enter raw input mode: {}",
                self.output
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        self.send(b"\x03");
    }

    pub fn choose(&mut self, index: usize) {
        for _ in 0..index {
            self.send(b"\x1b[B");
        }
        self.send(b"\r");
    }

    pub fn finish(&mut self) -> ExitStatus {
        let start = Instant::now();
        let mut acknowledged = false;
        loop {
            self.read();
            if !acknowledged && self.output.contains("RELSHIP_TEST_DONE:") {
                let current = terminal_mode(&self.slave);
                // On macOS the shell's first read after returning to canonical
                // mode clears PENDIN. The completion marker precedes that read.
                #[cfg(target_os = "macos")]
                if current.c_lflag ^ self.original.c_lflag == libc::PENDIN
                    && current.c_iflag == self.original.c_iflag
                    && start.elapsed() < TERMINAL_TIMEOUT
                {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                assert_eq!(
                    current.c_lflag, self.original.c_lflag,
                    "terminal local mode was not restored"
                );
                assert_eq!(
                    current.c_iflag, self.original.c_iflag,
                    "terminal input mode was not restored"
                );
                self.send(b"\n");
                acknowledged = true;
            }
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(
                    acknowledged,
                    "terminal owner exited without the mode check: {}",
                    self.output
                );
                return status;
            }
            assert!(
                start.elapsed() < TERMINAL_TIMEOUT,
                "terminal did not exit: {}",
                self.output
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
