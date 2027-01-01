use anyhow::{Context, Result, ensure};
use libloading::Library;
use ort::{ep, session::Session, value::Tensor};
use serde_json::Value;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    fs, ptr,
};
use unicode_normalization::UnicodeNormalization;

pub const MODEL: &str = "/data/en_US-lessac-medium.onnx";

pub fn check_files(model: &str) -> Result<()> {
    for path in [model.to_owned(), format!("{model}.json")] {
        fs::File::open(&path).with_context(|| format!("cannot open {path}"))?;
    }
    Ok(())
}

pub struct Voice {
    espeak: Library,
    config: Value,
}

fn clause_mark(term: c_int) -> Option<char> {
    // In eSpeak NG's translate.h, a colon shares the full-stop intonation.
    // Its clause type and 30-unit pause distinguish it from a sentence end.
    const CLAUSE_COLON: c_int = 0x40000 | 30;
    match term & 0xf7fff {
        CLAUSE_COLON => Some(':'),
        _ => match (term >> 12) & 7 {
            0 => Some('.'),
            1 => Some(','),
            2 => Some('?'),
            3 => Some('!'),
            _ => None,
        },
    }
}

// Numbers and symbols can expand to far more phonemes than their text length.
// Bound each inference, pausing at a clause end so numbers stay whole.
fn split_phonemes(mut phones: &str) -> Vec<&str> {
    const LIMIT: usize = 1000;
    let mut parts = Vec::new();
    while let Some((limit, _)) = phones.char_indices().nth(LIMIT) {
        let head = &phones[..limit];
        let end = head
            .rfind(['.', ',', '?', '!', ':'])
            .or_else(|| head.rfind(' '))
            .map_or(limit, |i| i + 1);
        let (part, rest) = phones.split_at(end);
        parts.push(part);
        phones = rest;
    }
    parts.push(phones);
    parts
}

impl Voice {
    pub fn new() -> Result<Self> {
        let config: Value = serde_json::from_slice(&fs::read(format!("{MODEL}.json"))?)?;
        ensure!(
            config["audio"]["sample_rate"] == 22050
                && config["espeak"]["voice"] == "en-us"
                && config["num_speakers"] == 1,
            "expected Lessac Medium"
        );
        // Only the synthesis worker accesses eSpeak's process-global state.
        let espeak = unsafe {
            let lib = Library::new("libespeak-ng.so.1")?;
            let init = lib
                .get::<unsafe extern "C" fn(c_int, c_int, *const c_char, c_int) -> c_int>(
                    b"espeak_Initialize",
                )?;
            let set =
                lib.get::<unsafe extern "C" fn(*const c_char) -> c_int>(b"espeak_SetVoiceByName")?;
            ensure!(
                init(2, 0, ptr::null(), 0x8000) > 0 && set(c"en-us".as_ptr()) == 0,
                "could not initialize eSpeak"
            );
            lib
        };
        Ok(Self { espeak, config })
    }

    fn phonemes(&self, text: &str) -> Result<String> {
        let input = CString::new(text)?;
        let mut pos = input.as_ptr().cast::<c_void>();
        let mut phones = String::new();
        // eSpeak advances the input pointer and reuses its result on the next call.
        unsafe {
            let next = self.espeak.get::<unsafe extern "C" fn(
                *mut *const c_void,
                c_int,
                c_int,
                *mut c_int,
            ) -> *const c_char>(
                b"espeak_TextToPhonemesWithTerminator"
            )?;
            while !pos.is_null() {
                let mut term = 0;
                let previous = pos;
                let result = next(&mut pos, 1, 2, &mut term);
                ensure!(!result.is_null() && previous != pos, "phonemization failed");
                let clause = CStr::from_ptr(result).to_str()?;
                if clause.is_empty() {
                    continue;
                }
                if !phones.is_empty() {
                    phones.push(' ');
                }
                let mut language_flag = false;
                for ch in clause.nfd() {
                    match ch {
                        '(' => language_flag = true,
                        ')' => language_flag = false,
                        _ if !language_flag => phones.push(ch),
                        _ => {}
                    }
                }
                if let Some(mark) = clause_mark(term) {
                    phones.push(mark);
                }
            }
        }
        Ok(phones)
    }

    pub fn synthesize(&self, session: &mut Session, text: &str) -> Result<Vec<u8>> {
        let mut audio = Vec::new();
        for phones in split_phonemes(&self.phonemes(text)?) {
            audio.extend(self.infer(session, phones)?);
        }
        Ok(audio)
    }

    fn infer(&self, session: &mut Session, phones: &str) -> Result<Vec<u8>> {
        let map = &self.config["phoneme_id_map"];
        let mut ids = vec![1, 0]; // Lessac BOS, padding
        for ch in phones.chars() {
            if let Some(values) = map[ch.to_string()].as_array() {
                for id in values {
                    ids.push(id.as_i64().context("invalid phoneme id")?);
                }
                ids.push(0);
            }
        }
        if ids.len() == 2 {
            return Ok(Vec::new());
        }
        ids.push(2); // EOS
        ensure!(ids.len() <= 2048, "sentence too long");
        let scales = ["noise_scale", "length_scale", "noise_w"]
            .map(|key| self.config["inference"][key].as_f64().unwrap_or(1.0) as f32);
        let n = ids.len();
        let output = session.run(ort::inputs![
            "input"=>Tensor::from_array(([1,n],ids))?,
            "input_lengths"=>Tensor::from_array(([1],vec![n as i64]))?,
            "scales"=>Tensor::from_array(([3],scales.to_vec()))?
        ])?;
        let (_, samples) = output[0].try_extract_tensor::<f32>()?;
        let peak = samples.iter().fold(1e-5_f32, |m, v| m.max(v.abs()));
        Ok(samples
            .iter()
            .flat_map(|s| ((s / peak * 32767.) as i16).to_le_bytes())
            .collect())
    }
}

pub fn load() -> Result<Session> {
    let env = ort::init_from("/libonnxruntime.so")?.build()?;
    let mut builder = Session::builder(&env)?
        .with_intra_threads(2)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .with_intra_op_spinning(false)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .with_execution_providers([ep::CPU::default().with_arena_allocator(false).build()])
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(builder.commit_from_file(MODEL)?)
}

#[test]
fn colon_keeps_its_pause_without_marking_voice_changes() {
    assert_eq!(clause_mark(0x4001e), Some(':'));
    assert_eq!(clause_mark(0x90028), Some('.'));
    assert_eq!(clause_mark(0x4101e), Some(','));
    assert_eq!(clause_mark(0x24000), None);
}

#[cfg(test)]
mod tests {
    use super::{check_files, split_phonemes};

    #[test]
    fn long_phonemes_split_between_numbers() {
        assert_eq!(split_phonemes("wˈʌn."), ["wˈʌn."]);
        for (phones, end) in [
            ("sˈɛvənti sˈɛvən, ".repeat(200), ','),
            ("sˈɛvən ".repeat(300), ' '),
            ("ɛ".repeat(2500), 'ɛ'),
        ] {
            let parts = split_phonemes(&phones);
            assert_eq!(parts.concat(), phones);
            assert!(parts.iter().all(|part| part.chars().count() <= 1000));
            let (_, cut) = parts.split_last().unwrap();
            assert!(!cut.is_empty() && cut.iter().all(|part| part.ends_with(end)));
        }
    }

    #[test]
    fn missing_files_are_named() {
        let error = check_files("/nonexistent/voice.onnx").unwrap_err();
        assert_eq!(error.to_string(), "cannot open /nonexistent/voice.onnx");

        // A model without its config: this test binary, which has no .json.
        let model = std::env::current_exe().unwrap().display().to_string();
        let error = check_files(&model).unwrap_err();
        assert_eq!(error.to_string(), format!("cannot open {model}.json"));
    }
}
