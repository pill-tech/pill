//! A terminal for the owner's own sign-in (`architecture/integrations`
//! §15.3): a `browser_session` sign-in opens a window on the owner's own
//! screen, and some CLIs open it only when they run at a terminal (uber-cli's
//! `uber login` checks `process.stdin.isTTY` and, for its own output, that
//! of stdout, and otherwise asks for `--phone`). Such a step
//! ([`pill_proto::integrations_exec::IntegrationRunSpec::terminal`], an
//! owner's step alone, never an agent's run) gets a pseudo-terminal for its
//! standard input and output; its standard error stays a pipe, so what it
//! says went wrong is still read apart.
//!
//! - **Nothing is typed into it**, but for one line end, once, where the
//!   manifest says what the step prints before it waits for a key
//!   ([`Keys`], [`pill_proto::integrations_exec::IntegrationRunSpec::terminal_enter_on`]):
//!   any other step that waits for input waits until its time runs out, as
//!   it would with no input at all.
//! - **Never the node's own terminal.** The far end is opened without
//!   becoming anyone's controlling terminal, and the step runs in its own
//!   process group, so it gets no terminal signals from it.
//! - **Read as a pipe is.** Output processing is off (`\n` stays `\n`,
//!   never `\r\n`) and echo is off; the far end closed reads as the end
//!   (`EIO` on Linux is the end, not an error).

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::pin::Pin;
use std::process::Stdio;
use std::task::{Context, Poll, ready};

use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncRead, ReadBuf};

/// The size the step is told its terminal is: wide enough that a CLI
/// laying out a code or a link does not wrap it.
const COLUMNS: u16 = 120;
const ROWS: u16 = 40;

/// The near end of a step's terminal: what it writes to its standard
/// output, read here.
pub(super) struct Terminal {
    near: AsyncFd<OwnedFd>,
}

/// The near end again, to type the one line end a step waits for: a handle
/// of its own beside [`Terminal`]'s, let go of once it has. While it is
/// held the near end stays open, so it never outlives the reading.
#[derive(Debug)]
pub(super) struct Keys {
    near: OwnedFd,
}

impl Keys {
    /// Types one line end, and nothing else. A step already gone reads
    /// nothing: that is no failure of the sign-in's.
    pub(super) fn enter(self) -> io::Result<()> {
        loop {
            // SAFETY: writes one byte from a live buffer to a descriptor we own.
            let wrote = unsafe { libc::write(self.near.as_raw_fd(), b"\n".as_ptr().cast(), 1) };
            if wrote == 1 {
                return Ok(());
            }
            let why = io::Error::last_os_error();
            if why.kind() != io::ErrorKind::Interrupted {
                return Err(why);
            }
        }
    }
}

impl Terminal {
    /// Its [`Keys`].
    pub(super) fn keys(&self) -> io::Result<Keys> {
        Ok(Keys { near: self.near.get_ref().try_clone()? })
    }
}

/// Puts `command`'s standard input and output on a new terminal's far end,
/// and gives back its near end to read. The far end is held by `command`
/// alone: drop it once the step has started, so the near end reads its end
/// when the step (and whatever it left holding the terminal) is gone.
pub(super) fn attach(command: &mut tokio::process::Command) -> io::Result<Terminal> {
    let (near, far) = open()?;
    command.stdin(Stdio::from(far.try_clone()?)).stdout(Stdio::from(far));
    Ok(Terminal { near: AsyncFd::new(near)? })
}

/// A new pseudo-terminal: its near end (non-blocking) and its far end, both
/// closed on exec (the child gets the far end as its own standard streams).
fn open() -> io::Result<(OwnedFd, OwnedFd)> {
    let (near, far) = open_ends()?;
    nonblocking(&near)?;
    as_a_pipe(&far)?;
    Ok((near, far))
}

/// Both ends opened closed on exec from the start, where the OS can: a
/// program another thread starts meanwhile never inherits either.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn open_ends() -> io::Result<(OwnedFd, OwnedFd)> {
    const FLAGS: libc::c_int = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
    // SAFETY: opens a new terminal's near end; its flags are passed to
    // `open` as they are.
    let near = unsafe { libc::posix_openpt(FLAGS) };
    if near < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `posix_openpt` succeeded, so it is an open descriptor of ours alone.
    let near = unsafe { OwnedFd::from_raw_fd(near) };
    // SAFETY: plain calls on the near end, a terminal's.
    if unsafe { libc::grantpt(near.as_raw_fd()) } != 0 || unsafe { libc::unlockpt(near.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut name = [0 as libc::c_char; 128];
    // SAFETY: the buffer is as long as said. It answers an error's number,
    // not -1.
    let named = unsafe { libc::ptsname_r(near.as_raw_fd(), name.as_mut_ptr(), name.len()) };
    if named != 0 {
        return Err(io::Error::from_raw_os_error(named));
    }
    // SAFETY: `ptsname_r` wrote a NUL-terminated name into `name`. The far
    // end is opened without becoming a controlling terminal.
    let far = unsafe { libc::open(name.as_ptr(), FLAGS) };
    if far < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `open` succeeded, so it is an open descriptor of ours alone.
    let far = unsafe { OwnedFd::from_raw_fd(far) };
    let size = libc::winsize { ws_row: ROWS, ws_col: COLUMNS, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: `TIOCSWINSZ` reads one live `winsize`.
    if unsafe { libc::ioctl(far.as_raw_fd(), libc::TIOCSWINSZ as _, &size) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((near, far))
}

/// Elsewhere (macOS): `openpty`, then each end closed on exec at once
/// after. A program another thread starts in between can inherit them; its
/// read still ends ([`super::owner_step`]'s drain and grace), and the pair
/// is let go of when that program is.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn open_ends() -> io::Result<(OwnedFd, OwnedFd)> {
    let (mut near, mut far): (libc::c_int, libc::c_int) = (-1, -1);
    let mut size = libc::winsize { ws_row: ROWS, ws_col: COLUMNS, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: both out-pointers are to live integers, the name is not asked
    // for, no settings are passed and the size is a live `winsize`. macOS's
    // `openpty` opens the far end without making it a controlling terminal.
    if unsafe { libc::openpty(&mut near, &mut far, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `openpty` succeeded, so both are open descriptors of ours alone.
    let (near, far) = unsafe { (OwnedFd::from_raw_fd(near), OwnedFd::from_raw_fd(far)) };
    for fd in [&near, &far] {
        cloexec(fd)?;
    }
    Ok((near, far))
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn cloexec(fd: &OwnedFd) -> io::Result<()> {
    // SAFETY: fcntl on a descriptor we own, reading and setting its flags.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) };
    if flags < 0 || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn nonblocking(fd: &OwnedFd) -> io::Result<()> {
    // SAFETY: fcntl on a descriptor we own, reading and setting its flags.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Output processing and echo off: what the step writes reads back as it
/// would from a pipe.
fn as_a_pipe(far: &OwnedFd) -> io::Result<()> {
    // SAFETY: `termios` is plain data, filled by `tcgetattr` before it is read.
    let mut settings: libc::termios = unsafe { std::mem::zeroed() };
    // SAFETY: a live `termios` and a terminal descriptor we own.
    if unsafe { libc::tcgetattr(far.as_raw_fd(), &mut settings) } != 0 {
        return Err(io::Error::last_os_error());
    }
    settings.c_oflag &= !libc::OPOST;
    settings.c_lflag &= !(libc::ECHO | libc::ECHONL);
    // SAFETY: as above.
    if unsafe { libc::tcsetattr(far.as_raw_fd(), libc::TCSANOW, &settings) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl AsyncRead for Terminal {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        loop {
            let mut guard = ready!(this.near.poll_read_ready(cx))?;
            let unfilled = buf.initialize_unfilled();
            let read = guard.try_io(|near| {
                // SAFETY: reads into the initialized, unfilled part of `buf`,
                // at most its length.
                let n = unsafe { libc::read(near.as_raw_fd(), unfilled.as_mut_ptr().cast(), unfilled.len()) };
                usize::try_from(n).map_err(|_| io::Error::last_os_error())
            });
            match read {
                Ok(Ok(n)) => {
                    buf.advance(n);
                    return Poll::Ready(Ok(()));
                }
                // The far end closed: Linux says so with `EIO`. The end.
                Ok(Err(why)) if why.raw_os_error() == Some(libc::EIO) => return Poll::Ready(Ok(())),
                Ok(Err(why)) => return Poll::Ready(Err(why)),
                Err(_would_block) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    /// Review 1 (r3) M4: both ends are closed on exec, the far end is a
    /// terminal, and the near end never blocks.
    #[test]
    fn both_ends_are_closed_on_exec_and_the_far_one_is_a_terminal() {
        let (near, far) = open().expect("a terminal");
        for fd in [&near, &far] {
            // SAFETY: reads the flags of a descriptor we own.
            let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) };
            assert!(flags >= 0 && flags & libc::FD_CLOEXEC != 0, "{flags}");
        }
        // SAFETY: as above.
        assert_eq!(unsafe { libc::isatty(far.as_raw_fd()) }, 1);
        // SAFETY: as above.
        let status = unsafe { libc::fcntl(near.as_raw_fd(), libc::F_GETFL) };
        assert!(status >= 0 && status & libc::O_NONBLOCK != 0, "{status}");
        // SAFETY: `winsize` is plain data, filled by `TIOCGWINSZ` before it is read.
        let mut size: libc::winsize = unsafe { std::mem::zeroed() };
        // SAFETY: `TIOCGWINSZ` fills one live `winsize`.
        assert_eq!(unsafe { libc::ioctl(far.as_raw_fd(), libc::TIOCGWINSZ as _, &mut size) }, 0);
        assert_eq!((size.ws_col, size.ws_row), (COLUMNS, ROWS));
    }

    /// A step run on it sees a terminal on its input and output, not on its
    /// error; what it writes reads back unchanged, and its end reads as the
    /// end once it is gone.
    #[tokio::test]
    async fn a_step_sees_a_terminal_and_its_end_reads_as_the_end() {
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args(["-c", "[ -t 0 ] && echo in; [ -t 1 ] && echo out; [ -t 2 ] || echo err-is-a-pipe; printf 'a\\nb\\n'"]).stderr(Stdio::piped()).kill_on_drop(true);
        let mut terminal = attach(&mut command).expect("a terminal");
        let child = command.spawn().expect("it starts");
        drop(command);
        let mut read = String::new();
        tokio::time::timeout(std::time::Duration::from_secs(10), terminal.read_to_string(&mut read)).await.expect("the end comes").expect("read");
        let out = child.wait_with_output().await.expect("it ends");
        assert!(out.status.success());
        assert_eq!(read, "in\nout\nerr-is-a-pipe\na\nb\n", "stdout: {read:?}");
        assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    }

    /// One line end typed reaches the step's standard input as one empty
    /// line, never shown back; with the keys let go of, the end still reads
    /// as the end.
    #[tokio::test]
    async fn one_line_end_typed_reaches_the_step_and_is_not_echoed() {
        let mut command = tokio::process::Command::new("/bin/sh");
        command.args(["-c", "printf 'Press any key'; read -r line; printf '\\n[%s]\\n' \"$line\""]).stderr(Stdio::null()).kill_on_drop(true);
        let mut terminal = attach(&mut command).expect("a terminal");
        let keys = terminal.keys().expect("its keys");
        let mut child = command.spawn().expect("it starts");
        drop(command);
        keys.enter().expect("typed");
        let mut read = String::new();
        tokio::time::timeout(std::time::Duration::from_secs(10), terminal.read_to_string(&mut read)).await.expect("the end comes").expect("read");
        assert!(child.wait().await.expect("it ends").success());
        assert_eq!(read, "Press any key\n[]\n");
    }
}
