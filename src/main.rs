mod voice;
mod worker;
mod wyoming;

use anyhow::{Result, ensure};
use std::{
    ffi::c_int,
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        mpsc::{self, SyncSender},
    },
    thread,
    time::Duration,
};

const VOICE: &str = "en_US-lessac-medium";
struct Request {
    text: String,
    reply: SyncSender<Result<Vec<u8>>>,
}

unsafe extern "C" {
    fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
    fn _exit(status: c_int) -> !;
}

// The kernel drops a signal that PID 1 has no handler for, so without this
// `docker stop` waits out its grace period and then kills the server.
extern "C" fn stop(_: c_int) {
    // _exit is async-signal-safe. The worker ends when its socket closes.
    unsafe { _exit(0) }
}

fn stop_on_signals() {
    const SIGINT: c_int = 2;
    const SIGTERM: c_int = 15;
    for signum in [SIGINT, SIGTERM] {
        unsafe { signal(signum, stop) };
    }
}

fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--health") {
        return wyoming::health(TcpStream::connect("127.0.0.1:10200")?);
    }
    if std::env::args().nth(1).as_deref() == Some("--worker") {
        return worker::run();
    }
    stop_on_signals();
    let seconds = std::env::var("PIPER_IDLE_SECONDS")
        .unwrap_or_else(|_| "3600".into())
        .parse()?;
    ensure!(seconds > 0, "idle interval must be positive");
    voice::check_files(voice::MODEL)?;
    let (tx, rx) = mpsc::sync_channel(8);
    thread::spawn(move || worker::serve(rx, Duration::from_secs(seconds)));
    let listener = TcpListener::bind("0.0.0.0:10200")?;
    println!("Listening on 10200 for {VOICE}, idle timeout {seconds}s");
    let slots = Arc::new(());
    for stream in listener.incoming() {
        let stream = stream?;
        if Arc::strong_count(&slots) > 32 {
            continue;
        }
        let slot = slots.clone();
        let tx = tx.clone();
        thread::spawn(move || {
            let _slot = slot;
            if let Err(e) = wyoming::serve(stream, tx) {
                eprintln!("Wyoming: {e}");
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        thread,
        time::Duration,
    };

    // Runs main in its own process, for the test below to stop.
    #[test]
    #[ignore = "started by stops_on_sigterm"]
    fn wait_for_stop() {
        // An idle interval of 0 ends main before it needs a model or the port.
        assert!(super::main().is_err());
        println!("\nwaiting");
        thread::sleep(Duration::from_secs(20));
    }

    #[test]
    fn stops_on_sigterm() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "tests::wait_for_stop",
                "--nocapture",
            ])
            .env("PIPER_IDLE_SECONDS", "0")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap() == "waiting"));
        let pid = child.id().to_string();
        assert!(
            Command::new("kill")
                .args(["-TERM", &pid])
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(child.wait().unwrap().code(), Some(0));
    }
}
