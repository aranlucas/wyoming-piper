mod voice;
mod worker;
mod wyoming;

use anyhow::{Result, ensure};
use std::{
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

fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--health") {
        return wyoming::health(TcpStream::connect("127.0.0.1:10200")?);
    }
    if std::env::args().nth(1).as_deref() == Some("--worker") {
        return worker::run();
    }
    let seconds = std::env::var("PIPER_IDLE_SECONDS")
        .unwrap_or_else(|_| "3600".into())
        .parse()?;
    ensure!(seconds > 0, "idle interval must be positive");
    std::fs::File::open(voice::MODEL)?;
    std::fs::File::open(format!("{}.json", voice::MODEL))?;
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
