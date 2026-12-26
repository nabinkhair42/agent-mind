//! Connections to agents on this computer, each with one time limit for everything that happens on it.

use crate::Res;
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// For one whole exchange, however many questions it takes.
pub const LIMIT: Duration = Duration::from_secs(10);

/// A new random id, as programs write them.
pub fn uuid() -> Res<String> {
    let new = "SELECT lower(format('%s-%s-4%s-8%s-%s', hex(randomblob(4)), hex(randomblob(2)), substr(hex(randomblob(2)), 2), substr(hex(randomblob(2)), 2), hex(randomblob(6))))";
    Ok(rusqlite::Connection::open_in_memory()?.query_row(new, [], |r| r.get(0))?)
}

/// Text for a web address. Everything but letters, digits and what is in `plain` is written as its bytes.
pub fn coded(text: &str, plain: &str) -> String {
    let byte = |b: u8| {
        if b.is_ascii_alphanumeric() || plain.as_bytes().contains(&b) {
            char::from(b).to_string()
        } else {
            format!("%{b:02X}")
        }
    };
    text.bytes().map(byte).collect()
}

/// A connection that fails when its time is over, also when the other side keeps sending a little.
pub struct Timed<S> {
    stream: S,
    ends: Instant,
}

/// Limits how long the next read or write can take.
pub trait Limited: Read + Write + Send {
    fn limit(&self, left: Duration) -> Result<()>;

    /// Waits until something can be read, where a read has no limit of its own.
    fn ready(&self, _: Duration) -> Result<()> {
        Ok(())
    }
}

impl Limited for TcpStream {
    fn limit(&self, left: Duration) -> Result<()> {
        self.set_read_timeout(Some(left))?;
        self.set_write_timeout(Some(left))
    }
}

#[cfg(unix)]
impl Limited for std::os::unix::net::UnixStream {
    fn limit(&self, left: Duration) -> Result<()> {
        self.set_read_timeout(Some(left))?;
        self.set_write_timeout(Some(left))
    }
}

/// A Windows pipe opened as a file has no limit for a read, so it is asked until something is there.
// shortcut: a write has none either. The questions are small and fit into the pipe, open it for overlapped writes if not.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Rust cannot look into a pipe without waiting")]
impl Limited for std::fs::File {
    fn limit(&self, _: Duration) -> Result<()> {
        Ok(())
    }

    fn ready(&self, left: Duration) -> Result<()> {
        use std::{os::windows::io::AsRawHandle, ptr::null_mut};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn PeekNamedPipe(
                pipe: *mut std::ffi::c_void,
                buffer: *mut u8,
                size: u32,
                read: *mut u32,
                available: *mut u32,
                left: *mut u32,
            ) -> i32;
        }
        let (began, mut available) = (Instant::now(), 0);
        loop {
            // SAFETY: the handle is open for as long as `self`, and the only place written to is `available`.
            let there =
                unsafe { PeekNamedPipe(self.as_raw_handle(), null_mut(), 0, null_mut(), &mut available, null_mut()) };
            if there == 0 || available > 0 {
                return Ok(()); // After an error the read says what is wrong.
            }
            if began.elapsed() >= left {
                return Err(Error::new(ErrorKind::TimedOut, "no answer in time"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl<S: Limited> Timed<S> {
    pub fn new(stream: S, ends: Instant) -> Result<Self> {
        stream.limit(left(ends)?)?;
        Ok(Self { stream, ends })
    }

    fn next(&mut self) -> Result<&mut S> {
        // macOS refuses a new limit once the other side has closed. Nothing blocks then, and the last limit still holds.
        let _ = self.stream.limit(left(self.ends)?);
        Ok(&mut self.stream)
    }
}

impl<S: Limited> Read for Timed<S> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
        let left = left(self.ends)?;
        let stream = self.next()?;
        stream.ready(left)?;
        stream.read(buffer)
    }
}

impl<S: Limited> Write for Timed<S> {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.next()?.write(bytes)
    }

    fn flush(&mut self) -> Result<()> {
        self.stream.flush()
    }
}

/// A connection that can get another end, for one that stays open.
pub trait Until {
    fn until(&mut self, ends: Instant);
}

impl<S> Until for Timed<S> {
    fn until(&mut self, ends: Instant) {
        self.ends = ends;
    }
}

impl<S: Until + ?Sized> Until for Box<S> {
    fn until(&mut self, ends: Instant) {
        (**self).until(ends);
    }
}

/// Waits until the other side says something, and then gives it `LIMIT` for all of it. Once a second it asks whether to go
/// on, and gives false when not.
pub fn wait<S: Read + Until>(
    stream: &mut BufReader<S>,
    silence: Duration,
    mut go_on: impl FnMut() -> bool,
) -> Res<bool> {
    let began = Instant::now();
    loop {
        stream.get_mut().until(Instant::now() + Duration::from_secs(1));
        match stream.fill_buf().map(|bytes| !bytes.is_empty()) {
            Ok(true) => {
                stream.get_mut().until(Instant::now() + LIMIT);
                return Ok(true);
            }
            Ok(false) => return Err("it closed the connection".into()),
            Err(e) if !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {
                return Err(e.into());
            }
            Err(_) if began.elapsed() >= silence => return Err("it says nothing any more".into()),
            Err(_) => {}
        }
        if !go_on() {
            stream.get_mut().until(Instant::now() + LIMIT); // There can be a last word.
            return Ok(false);
        }
    }
}

fn left(ends: Instant) -> Result<Duration> {
    let left = ends.saturating_duration_since(Instant::now());
    if left.is_zero() { Err(Error::new(ErrorKind::TimedOut, "no answer in time")) } else { Ok(left) }
}

/// Connects to `host:port`, but only on this computer: what is sent there holds a password.
pub fn connect(address: &str, ends: Instant) -> Res<Timed<TcpStream>> {
    let mut failed = "its address is not on this computer".into();
    for socket in address.to_socket_addrs()?.filter(|s| s.ip().is_loopback() || s.ip().is_unspecified()) {
        match TcpStream::connect_timeout(&socket, left(ends)?) {
            Ok(stream) => return Ok(Timed::new(stream, ends)?),
            Err(e) => failed = e.into(),
        }
    }
    Err(failed)
}

/// Whether nobody listens there any more: an agent that has quit can leave its address behind.
pub fn gone(e: &crate::Error) -> bool {
    matches!(e, crate::Error::Io(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn waiting_ends_when_nobody_waits_any_more_or_the_other_side_is_gone() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let mut stream = BufReader::new(connect(&address, Instant::now() + LIMIT).unwrap());
        let mut other = listener.accept().unwrap().0;
        other.write_all(b"a").unwrap();
        assert!(wait(&mut stream, LIMIT, || false).unwrap(), "something came");
        stream.read_exact(&mut [0]).unwrap();
        assert!(!wait(&mut stream, LIMIT, || false).unwrap());
        stream.get_mut().write_all(b"bye").unwrap();
        assert!(wait(&mut stream, Duration::ZERO, || true).unwrap_err().to_string().contains("nothing any more"));
        drop(other);
        assert!(wait(&mut stream, LIMIT, || true).is_err());
    }

    #[test]
    fn an_agent_that_has_quit_is_told_from_one_that_is_silent() {
        let quit = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().to_string();
        assert!(gone(&connect(&quit, Instant::now() + LIMIT).map(drop).unwrap_err()));
        assert!(gone(&std::fs::read("/no/such/socket").unwrap_err().into()));
        let silent = std::io::Error::from(ErrorKind::TimedOut);
        assert!(!gone(&silent.into()) && !gone(&"no answer".into()));
    }

    #[test]
    fn a_slow_answer_ends_in_time_and_other_computers_are_refused() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let mut stream = listener.accept().unwrap().0;
            while stream.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let began = Instant::now();
        let mut stream = connect(&address, began + Duration::from_millis(300)).unwrap();
        assert!(stream.read_to_end(&mut Vec::new()).is_err());
        assert!(began.elapsed() >= Duration::from_millis(300), "it reads until then");
        let refused = connect("192.0.2.1:80", Instant::now() + LIMIT).map(drop).unwrap_err().to_string();
        assert!(refused.contains("not on this computer"), "{refused}");
    }
}
