use super::{Request, VOICE};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    sync::mpsc::{self, SyncSender},
    time::Duration,
};

fn info() -> Value {
    let attribution = json!({"name":"rhasspy","url":"https://github.com/rhasspy/piper"});
    json!({"tts":[{"name":"piper","installed":true,"attribution":attribution,
        "description":"Local Piper speech","version":env!("CARGO_PKG_VERSION"),
        "supports_synthesize_streaming":true,
        "voices":[{"name":VOICE,"description":"lessac (medium)","installed":true,
        "languages":["en_US"],"attribution":attribution}]}]})
}

// Wyoming permits both inline JSON and a separate length-delimited JSON body.
fn read(reader: &mut impl BufRead) -> Result<Option<Value>> {
    let mut line = String::new();
    if reader.take(65536).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    ensure!(line.ends_with('\n'), "invalid header");
    let mut event: Value = serde_json::from_str(&line)?;
    ensure!(event["type"].is_string(), "missing event type");
    ensure!(
        event["payload_length"].as_u64().unwrap_or(0) == 0,
        "unexpected payload"
    );
    if let Some(n) = event["data_length"].as_u64().filter(|n| *n > 0) {
        ensure!(n <= 65536, "oversize event");
        let mut data = vec![0; n as usize];
        reader.read_exact(&mut data)?;
        event["data"] = serde_json::from_slice(&data)?;
    }
    Ok(Some(event))
}

fn send(out: &mut TcpStream, kind: &str, data: Value, payload: &[u8]) -> Result<()> {
    let header = json!({"type":kind,"data":data,"payload_length":payload.len()});
    writeln!(out, "{header}")?;
    out.write_all(payload)?;
    Ok(())
}

pub fn health(mut stream: TcpStream) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    send(&mut stream, "describe", json!({}), &[])?;
    let event = read(&mut BufReader::new(stream))?.context("missing response")?;
    ensure!(
        event["data"]["tts"][0]["voices"][0]["name"] == VOICE,
        "voice unavailable"
    );
    Ok(())
}

fn check_voice(data: &Value) -> Result<()> {
    if let Some(name) = data["voice"]["name"].as_str() {
        ensure!(
            name == VOICE || name.is_empty(),
            "only {VOICE} is installed"
        );
    }
    Ok(())
}

// Wait for whitespace after a sentence boundary, including across text chunks.
// Bound long unpunctuated passages to keep inference memory predictable.
fn boundary(text: &str, finish: bool) -> Option<usize> {
    let mut sentence_end = false;
    let mut space = None;
    for (i, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if sentence_end || ch == '\n' {
                return Some(i + ch.len_utf8());
            }
            space = Some(i + ch.len_utf8());
        }
        if i >= 320 {
            return Some(space.unwrap_or(i));
        }
        sentence_end = match ch {
            '.' | '!' | '?' | '。' => true,
            // Keep trailing quotes and brackets with the preceding punctuation.
            '"' | '\'' | '”' | '’' | '»' | ')' | ']' | '}' => sentence_end,
            _ => false,
        };
    }
    (finish && !text.is_empty()).then_some(text.len())
}

fn speak(
    out: &mut TcpStream,
    tx: &SyncSender<Request>,
    pending: &mut String,
    finish: bool,
) -> Result<()> {
    let format = json!({"rate":22050,"width":2,"channels":1});
    while let Some(end) = boundary(pending, finish) {
        let sentence: String = pending.drain(..end).collect();
        if sentence.trim().is_empty() {
            continue;
        }
        let (reply, rx) = mpsc::sync_channel(1);
        tx.try_send(Request {
            text: sentence.trim().into(),
            reply,
        })
        .map_err(|_| anyhow::anyhow!("synthesis queue unavailable"))?;
        let audio = rx.recv_timeout(Duration::from_secs(60))??;
        for chunk in audio.chunks(8192) {
            send(out, "audio-chunk", format.clone(), chunk)?;
        }
    }
    Ok(())
}

pub fn serve(mut out: TcpStream, tx: SyncSender<Request>) -> Result<()> {
    out.set_read_timeout(Some(Duration::from_secs(90)))?;
    out.set_write_timeout(Some(Duration::from_secs(15)))?;
    let mut input = BufReader::new(out.try_clone()?);
    let mut pending = String::new();
    let mut streaming = false;
    let result: Result<()> = (|| {
        while let Some(event) = read(&mut input)? {
            let data = &event["data"];
            match event["type"].as_str().unwrap() {
                "describe" => send(&mut out, "info", info(), &[])?,
                // Some clients send the complete text again for legacy servers.
                "synthesize" if streaming => continue,
                kind @ ("synthesize" | "synthesize-start") => {
                    ensure!(!streaming, "already streaming");
                    check_voice(data)?;
                    streaming = kind == "synthesize-start";
                    send(
                        &mut out,
                        "audio-start",
                        json!({"rate":22050,"width":2,"channels":1}),
                        &[],
                    )?;
                    if !streaming {
                        pending.push_str(data["text"].as_str().context("missing text")?);
                        speak(&mut out, &tx, &mut pending, true)?;
                        send(&mut out, "audio-stop", json!({}), &[])?;
                    }
                }
                "synthesize-chunk" if streaming => {
                    pending.push_str(data["text"].as_str().context("missing chunk")?);
                    speak(&mut out, &tx, &mut pending, false)?;
                }
                "synthesize-stop" if streaming => {
                    speak(&mut out, &tx, &mut pending, true)?;
                    send(&mut out, "audio-stop", json!({}), &[])?;
                    send(&mut out, "synthesize-stopped", json!({}), &[])?;
                    streaming = false;
                }
                _ => bail!("unsupported Wyoming event"),
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = send(
            &mut out,
            "error",
            json!({"text":"Piper request failed","code":"synthesis_failed"}),
            &[],
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_back_to_back_events() {
        let body = r#"{"text":"héllo"}"#;
        let input = format!(
            "{{\"type\":\"synthesize\",\"data_length\":{}}}\n{}{{\"type\":\"describe\"}}\n",
            body.len(),
            body
        );
        let mut stream = input.as_bytes();
        assert_eq!(read(&mut stream).unwrap().unwrap()["data"]["text"], "héllo");
        assert_eq!(read(&mut stream).unwrap().unwrap()["type"], "describe");
        assert!(read(&mut stream).unwrap().is_none());
    }

    #[test]
    fn limit_frames_and_reject_uninstalled_voices() {
        assert!(
            read(&mut b"{\"type\":\"synthesize\",\"data_length\":999999999}\n".as_slice()).is_err()
        );
        assert!(check_voice(&json!({"voice":{"name":"missing"}})).is_err());
    }

    #[test]
    fn streaming_keeps_closing_marks_with_the_sentence() {
        for sentence in [r#"She said "Go.""#, "(Ready?)", "He said (“Go!”)"] {
            // Punctuation, closing marks and whitespace can arrive separately.
            assert_eq!(boundary(sentence, false), None);
            let text = format!("{sentence}\u{2003}Next.");
            let end = boundary(&text, false).unwrap();
            assert_eq!(text[..end].trim_end(), sentence);
            assert_eq!(&text[end..], "Next.");
        }
        assert_eq!(boundary("The “price” is (1.25) today", false), None);
        assert_eq!(boundary("Really?”she asked", false), None);
    }

    #[test]
    fn streaming_boundaries() {
        assert_eq!(boundary("Cost is 1.25", false), None);
        assert_eq!(boundary("Done. Next", false), Some(6));
        assert_eq!(boundary("Done", true), Some(4));
        let text = "€".repeat(200);
        let end = boundary(&text, false).unwrap();
        assert!(text.is_char_boundary(end) && end < text.len());
    }
}
