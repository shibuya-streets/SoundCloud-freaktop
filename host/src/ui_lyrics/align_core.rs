use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::io::MediaSourceStream;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// audio file -> 16 kHz mono
fn decode(path: &Path) -> Res<Vec<f32>> {
    let stream = MediaSourceStream::new(Box::new(File::open(path)?), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(&Default::default(), stream, &Default::default(), &Default::default())?
        .format;
    let track = format.default_track().ok_or("no audio")?.clone();
    let mut decoder = symphonia::default::get_codecs().make(&track.codec_params, &Default::default())?;
    let (mut mono, mut rate) = (Vec::new(), 44100u32);
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != track.id {
            continue;
        }
        let Ok(buf) = decoder.decode(&packet) else { continue };
        let spec = *buf.spec();
        rate = spec.rate;
        let mut samples = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
        samples.copy_interleaved_ref(buf);
        let ch = spec.channels.count();
        mono.extend(samples.samples().chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32));
    }
    let step = rate as f64 / 16000.0;
    Ok((0..(mono.len() as f64 / step) as usize)
        .map(|i| mono[(i as f64 * step) as usize])
        .collect())
}

fn clean(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// match heard words to the known lyrics, return timed LRC
fn to_lrc(text: &str, heard: &[(String, f64)]) -> Res<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let words: Vec<(usize, String)> = lines
        .iter()
        .enumerate()
        .flat_map(|(i, l)| l.split_whitespace().map(move |w| (i, clean(w))))
        .filter(|(_, w)| !w.is_empty())
        .collect();
    let (n, m) = (words.len(), heard.len());
    let mut best = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            best[i][j] = if words[i].1 == heard[j].0 {
                best[i + 1][j + 1] + 1
            } else {
                best[i + 1][j].max(best[i][j + 1])
            };
        }
    }
    let mut times: Vec<Option<f64>> = vec![None; lines.len()];
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if words[i].1 == heard[j].0 {
            times[words[i].0].get_or_insert(heard[j].1);
            i += 1;
            j += 1;
        } else if best[i + 1][j] >= best[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let found = times.iter().flatten().count();
    if found * 3 < lines.len() || found == 0 {
        return Err("could not recognise enough of the song".into());
    }
    // unmatched lines are spread between their matched neighbours
    let mut out = String::new();
    let mut last = 0.0;
    for (k, line) in lines.iter().enumerate() {
        let t = times[k].unwrap_or_else(|| {
            match times[k..].iter().enumerate().find_map(|(d, t)| t.map(|t| (d, t))) {
                Some((d, next)) => last + (next - last) / (d as f64 + 1.0),
                None => last + 3.0,
            }
        });
        last = t;
        let cs = (t * 100.0) as u64;
        out += &format!("[{:02}:{:02}.{:02}]{line}\n", cs / 6000, cs / 100 % 60, cs % 100);
    }
    Ok(out)
}

pub fn align(model: &Path, audio: &Path, text: &str) -> Res<String> {
    let pcm = decode(audio)?;
    let ctx = WhisperContext::new_with_params(
        model.to_str().ok_or("bad model path")?,
        WhisperContextParameters::default(),
    )?;
    let mut state = ctx.create_state()?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some("auto"));
    params.set_token_timestamps(true);
    params.set_split_on_word(true);
    params.set_max_len(1);
    state.full(params, &pcm)?;
    let heard: Vec<(String, f64)> = state
        .as_iter()
        .filter_map(|s| {
            let word = clean(&s.to_str_lossy().ok()?);
            (!word.is_empty()).then(|| (word, s.start_timestamp() as f64 / 100.0))
        })
        .collect();
    to_lrc(text, &heard)
}
