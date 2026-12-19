// Keep the native runtime in one reusable process. Exiting it on idle releases
// the ONNX environment, model weights, allocator pools and eSpeak state together.
use crate::{Request, VOICE, voice};
use anyhow::{Result, ensure};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::Duration,
};

pub fn run() -> Result<()> {
    let socket = UnixStream::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    let mut stream = BufReader::new(socket);
    let engine = voice::Voice::new()?;
    let mut session = voice::load()?;
    let mut line = String::new();
    loop {
        line.clear();
        if stream.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let audio = engine.synthesize(&mut session, line.trim())?;
        stream
            .get_mut()
            .write_all(&(audio.len() as u32).to_be_bytes())?;
        stream.get_mut().write_all(&audio)?;
    }
}

struct Engine {
    child: Child,
    stream: UnixStream,
}

impl Engine {
    fn start() -> Result<Self> {
        let (stream, peer) = UnixStream::pair()?;
        stream.set_read_timeout(Some(Duration::from_secs(50)))?;
        let child = Command::new(std::env::current_exe()?)
            .arg("--worker")
            .stdin(Stdio::from(OwnedFd::from(peer)))
            .spawn()?;
        Ok(Self { child, stream })
    }

    fn speak(&mut self, text: &str) -> Result<Vec<u8>> {
        writeln!(self.stream, "{}", text.replace(['\n', '\r'], " "))?;
        let mut size = [0; 4];
        self.stream.read_exact(&mut size)?;
        let size = u32::from_be_bytes(size) as usize;
        ensure!((0..=16_000_000).contains(&size), "unexpected audio size");
        let mut audio = vec![0; size];
        self.stream.read_exact(&mut audio)?;
        Ok(audio)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn serve(requests: Receiver<Request>, idle: Duration) {
    let mut engine = None;
    loop {
        let request = match requests.recv_timeout(idle) {
            Ok(r) => r,
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {
                if engine.take().is_some() {
                    println!("Unloaded {VOICE} after {} idle seconds", idle.as_secs());
                }
                continue;
            }
        };
        let result = (|| {
            if engine.is_none() {
                engine = Some(Engine::start()?);
            }
            engine.as_mut().unwrap().speak(&request.text)
        })();
        if result.is_err() {
            engine = None;
        }
        let _ = request.reply.send(result);
    }
}
