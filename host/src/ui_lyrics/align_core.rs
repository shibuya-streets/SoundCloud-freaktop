use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::io::MediaSourceStream;
use whisper_rs::{
    DtwMode, DtwModelPreset, DtwParameters, FullParams, SamplingStrategy, WhisperContext,
    WhisperContextParameters,
};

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
        .map(|i| {
            let part = &mono[(i as f64 * step) as usize..(((i + 1) as f64 * step) as usize).min(mono.len())];
            part.iter().sum::<f32>() / part.len().max(1) as f32
        })
        .collect())
}

fn clean(word: &str) -> String {
    word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).map(|c| if c == 'ё' { 'е' } else { c }).collect()
}

/// same word, allowing for a few misheard letters
fn same(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a == b {
        return true;
    }
    let long = a.len().max(b.len());
    if a.len().min(b.len()) < 3 {
        return false;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (diag + usize::from(x != y)).min(row[j] + 1).min(row[j + 1] + 1);
            diag = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()] * 5 <= long * 2
}

/// match heard words to the known lyrics, return timed LRC
fn to_lrc(text: &str, heard: &[(String, f64)]) -> Res<String> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !(l.contains('[') && l.contains(']'))).collect();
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
            best[i][j] = if same(&words[i].1, &heard[j].0) {
                best[i + 1][j + 1] + words[i].1.chars().count().pow(2) as u32
            } else {
                best[i + 1][j].max(best[i][j + 1])
            };
        }
    }
    // per line: (start, time of last heard word)
    let mut times: Vec<Option<(f64, f64)>> = vec![None; lines.len()];
    let (mut i, mut j, mut prev) = (0, 0, 0.0f64);
    let mut hits = vec![0usize; lines.len()];
    while i < n && j < m {
        if same(&words[i].1, &heard[j].0)
            && best[i][j] == best[i + 1][j + 1] + words[i].1.chars().count().pow(2) as u32
        {
            let (line, t) = (words[i].0, heard[j].1);
            let before = words[..i].iter().rev().take_while(|w| w.0 == line).count();
            let start = (t - before as f64 * 0.3).max(prev).min(t);
            hits[line] += words[i].1.chars().count();
            times[line].get_or_insert((start, t)).1 = t;
            prev = t + 0.2;
            i += 1;
            j += 1;
        } else if best[i + 1][j] >= best[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    for (k, time) in times.iter_mut().enumerate() {
        let total: usize = words.iter().filter(|w| w.0 == k).map(|w| w.1.chars().count()).sum();
        if hits[k] * 3 < total {
            *time = None;
        }
    }
    let found = times.iter().flatten().count();
    if found * 7 < lines.len() || found == 0 {
        return Err(format!("could not recognise enough ({found} of {} lines)", lines.len()).into());
    }
    // a line nobody heard waits until the previous one is over
    let mut out = String::new();
    let (mut last, mut end) = (0.0f64, 0.0f64);
    for (k, line) in lines.iter().enumerate() {
        let t = match times[k] {
            Some((start, heard_end)) => {
                end = heard_end;
                start
            }
            None => {
                let from = last.max(end) + 0.3;
                let next = times[k..].iter().enumerate().find_map(|(d, t)| t.map(|t| (d, t.0)));
                match next {
                    Some((d, next)) => {
                        let count = |l: &&str| l.split_whitespace().count();
                        let sung: usize = lines[k..k + d].iter().map(count).sum();
                        let late = next - sung as f64 * 0.4;
                        late.max(from).min(next - (next - from).max(0.0) / (d as f64 + 1.0) * 0.5).max(last)
                    }
                    None => from + 1.5,
                }
            }
        };
        last = t;
        let cs = (t * 100.0) as u64;
        out += &format!("[{:02}:{:02}.{:02}]{line}\n", cs / 6000, cs / 100 % 60, cs % 100);
    }
    Ok(out)
}

pub fn align(model: &Path, audio: &Path, text: &str) -> Res<String> {
    let pcm = decode(audio)?;
    let mut setup = WhisperContextParameters::default();
    setup.flash_attn(false).dtw_parameters(DtwParameters {
        mode: DtwMode::ModelPreset { model_preset: DtwModelPreset::Small },
        ..Default::default()
    });
    let ctx = WhisperContext::new_with_params(model.to_str().ok_or("bad model path")?, setup)?;
    let cyr = |c: char| ('\u{400}'..='\u{4ff}').contains(&c);
    let ukrainian = text.chars().any(|c| "іїєґ".contains(c));
    let mut passes = Vec::new();
    if text.chars().any(cyr) {
        passes.push((if ukrainian { "uk" } else { "ru" }, true));
    }
    if text.chars().any(|c| c.is_ascii_alphabetic()) {
        passes.push(("en", false));
    }
    if passes.len() < 2 && !text.chars().any(cyr) {
        passes = vec![("auto", false)];
    }
    let both = passes.len() > 1;
    let mut heard: Vec<(String, f64)> = Vec::new();
    for (language, russian) in passes {
        let mut state = ctx.create_state()?;
        let mut params = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
        params.set_language(Some(language));
        params.set_no_context(true);
        params.set_token_timestamps(true);
        params.set_split_on_word(true);
        params.set_max_len(1);
        state.full(params, &pcm)?;
        heard.extend(state.as_iter().filter_map(|s| {
            let word = clean(&s.to_str_lossy().ok()?);
            let dtw = s.get_token(0).map_or(-1, |t| t.token_data().t_dtw);
            let at = if dtw >= 0 { dtw } else { s.start_timestamp() };
            let keep = !word.is_empty() && (!both || word.chars().any(cyr) == russian);
            keep.then(|| (word, at as f64 / 100.0))
        }));
    }
    heard.sort_by(|a, b| a.1.total_cmp(&b.1));
    let log: String = heard.iter().map(|(w, t)| format!("{t:.2} {w}\n")).collect();
    let _ = std::fs::write(model.with_file_name("heard.txt"), log);
    to_lrc(text, &heard)
}
