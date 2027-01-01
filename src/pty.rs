use libc::{self as c, termios, winsize};
use std::{
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::process::CommandExt,
    process::Command,
};

fn checked(n: i32) -> io::Result<i32> {
    if n < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(n)
    }
}

pub fn size() -> io::Result<winsize> {
    unsafe {
        let mut w: winsize = std::mem::zeroed();
        checked(c::ioctl(0, c::TIOCGWINSZ, &mut w))?;
        if w.ws_col == 0 || w.ws_row == 0 || u32::from(w.ws_col) * u32::from(w.ws_row) > 2_000_000 {
            return Err(io::Error::other("invalid terminal dimensions"));
        }
        Ok(w)
    }
}

pub struct Terminal(termios);
impl Terminal {
    pub fn attach(command: &mut Command, mut size: winsize) -> io::Result<(Self, OwnedFd, i32)> {
        unsafe {
            let mut original = std::mem::zeroed();
            checked(c::tcgetattr(0, &mut original))?;
            let mut master = -1;
            let pid = checked(c::forkpty(
                &mut master,
                std::ptr::null_mut(),
                &raw mut original,
                &raw mut size,
            ))?;
            if pid == 0 {
                let _ = command.exec();
                c::_exit(126);
            }
            let fd = OwnedFd::from_raw_fd(master);
            checked(c::fcntl(master, c::F_SETFL, c::O_NONBLOCK))?;
            let mut raw = original;
            c::cfmakeraw(&mut raw);
            checked(c::tcsetattr(0, c::TCSANOW, &raw))?;
            Ok((Self(original), fd, pid))
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        unsafe {
            c::tcsetattr(0, c::TCSANOW, &self.0);
        }
    }
}

pub fn resize(fd: &OwnedFd, w: &winsize) -> io::Result<()> {
    checked(unsafe { c::ioctl(fd.as_raw_fd(), c::TIOCSWINSZ, w) })?;
    Ok(())
}

pub fn wait(pid: i32) -> io::Result<i32> {
    let mut status = 0;
    checked(unsafe { c::waitpid(pid, &mut status, 0) })?;
    Ok(if c::WIFEXITED(status) {
        c::WEXITSTATUS(status)
    } else {
        128 + c::WTERMSIG(status)
    })
}

pub fn stdin_ready(timeout: i32) -> io::Result<bool> {
    let mut stdin = c::pollfd {
        fd: 0,
        events: c::POLLIN,
        revents: 0,
    };
    checked(unsafe { c::poll(&mut stdin, 1, timeout) }).map(|n| n > 0)
}

pub fn poll(master: &OwnedFd, write: bool, timeout: i32) -> io::Result<(bool, bool)> {
    let mut fds = [
        c::pollfd {
            fd: master.as_raw_fd(),
            events: c::POLLIN | if write { c::POLLOUT } else { 0 },
            revents: 0,
        },
        c::pollfd {
            fd: if write { -1 } else { 0 },
            events: c::POLLIN,
            revents: 0,
        },
    ];
    checked(unsafe { c::poll(fds.as_mut_ptr(), 2, timeout) })?;
    Ok((fds[0].revents != 0, fds[1].revents != 0))
}

pub fn read(fd: i32, buf: &mut [u8]) -> io::Result<usize> {
    checked(unsafe { c::read(fd, buf.as_mut_ptr().cast(), buf.len()) as i32 }).map(|n| n as usize)
}

pub fn send(fd: &OwnedFd, data: &[u8]) -> io::Result<usize> {
    checked(unsafe { c::write(fd.as_raw_fd(), data.as_ptr().cast(), data.len()) as i32 })
        .map(|n| n as usize)
}
