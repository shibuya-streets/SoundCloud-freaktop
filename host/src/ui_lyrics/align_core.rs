//! Forced alignment: the words are known, we only look for when each line is sung.
use std::fs::File;
use std::path::Path;
use ort::session::Session;
use ort::value::Tensor;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::io::MediaSourceStream;

type Res<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const VOCAB: &str = "-aienoutsrmkldghybpwcvjzf'qx";
const SIZE: usize = 28;
const HOP: usize = 320;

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

fn roman(c: char) -> &'static str {
    const CYR: &str = "абвгдежзийклмнопрстуфхцчшщъыьэюяёіїєґ";
    const LAT: [&str; 38] = ["a","b","v","g","d","e","zh","z","i","i","k","l","m","n","o","p","r","s","t","u","f","kh","ts","ch","sh","shch","","y","'","e","yu","ya","e","i","i","e","g",""];
    CYR.chars().position(|x| x == c).map_or("", |i| LAT[i])
}

/// one line of lyrics -> token ids of the model
fn tokens(line: &str) -> Vec<usize> {
    let cyrillic = line.chars().any(|c| ('а'..='я').contains(&c));
    let digits: [&str; 10] = if cyrillic {
        ["nol","odin","dva","tri","chetyre","pyat","shest","sem","vosem","devyat"]
    } else {
        ["zero","one","two","three","four","five","six","seven","eight","nine"]
    };
    let mut out = String::new();
    for c in line.chars().flat_map(char::to_lowercase) {
        if let Some(d) = c.to_digit(10) {
            out += digits[d as usize];
        } else if c.is_ascii_alphabetic() || c == '\'' {
            out.push(c);
        } else {
            out += roman(c);
        }
    }
    out.chars().filter_map(|c| VOCAB.find(c)).filter(|&i| i > 0).collect()
}

/// CTC Viterbi: returns the first frame of every token
fn viterbi(lp: &[f32], want: &[usize], breaks: &[bool]) -> Res<Vec<usize>> {
    let (frames, states) = (lp.len() / SIZE, want.len() * 2 + 1);
    if want.is_empty() || frames < want.len() * 2 {
        return Err("lyrics do not fit this audio".into());
    }
    let mut score = vec![f32::NEG_INFINITY; states];
    let mut back = vec![0u8; frames * states];
    for t in 0..frames {
        let row = &lp[t * SIZE..(t + 1) * SIZE];
        // between lines, unlisted singing and ad-libs are cheap to skip
        let any = row[1..].iter().copied().fold(f32::NEG_INFINITY, f32::max) - 2.0;
        let mut next = vec![f32::NEG_INFINITY; states];
        for s in 0..states {
            let (mut best, mut step) = if t == 0 {
                (if s < 2 { 0.0 } else { f32::NEG_INFINITY }, 0)
            } else {
                (score[s], 0)
            };
            if t > 0 && s >= 1 && score[s - 1] > best {
                (best, step) = (score[s - 1], 1);
            }
            if t > 0 && s >= 2 && s % 2 == 1 && want[s / 2] != want[s / 2 - 1] && score[s - 2] > best {
                (best, step) = (score[s - 2], 2);
            }
            let emit = if s % 2 == 1 {
                row[want[s / 2]]
            } else if breaks[s / 2] {
                row[0].max(any)
            } else {
                row[0]
            };
            next[s] = best + emit;
            back[t * states + s] = step;
        }
        score = next;
    }
    let mut s = if score[states - 1] > score[states - 2] { states - 1 } else { states - 2 };
    let mut first = vec![0; want.len()];
    for t in (0..frames).rev() {
        if s % 2 == 1 {
            first[s / 2] = t;
        }
        s -= back[t * states + s] as usize;
    }
    Ok(first)
}

/// run the model over the song in 30 s windows with 2 s of context per side
fn emissions(model: &Path, pcm: &[f32]) -> Res<Vec<f32>> {
    // our own runtime from the dll, the app already has another one linked in
    let runtime = model.with_file_name("onnxruntime.dll");
    if !runtime.exists() {
        return Err("onnxruntime.dll is missing next to the app".into());
    }
    ort::init_from(runtime.to_string_lossy()).commit()?;
    let mut session = Session::builder()?.commit_from_file(model)?;
    let (core, side) = (26 * 16000, 2 * 16000);
    let mut out = Vec::new();
    for start in (0..pcm.len()).step_by(core) {
        let from = start.saturating_sub(side);
        let to = (start + core + side).min(pcm.len());
        let mut part = pcm[from..to].to_vec();
        part.resize(part.len().max(16000), 0.0);
        let input = Tensor::from_array(([1usize, part.len()], part))?;
        let result = session.run(ort::inputs![input])?;
        let (_, data) = result[0].try_extract_tensor::<f32>()?;
        let available = data.len() / SIZE;
        for f in (start - from) / HOP..(start - from + core.min(pcm.len() - start)) / HOP {
            let f = f.min(available.saturating_sub(1));
            out.extend_from_slice(&data[f * SIZE..(f + 1) * SIZE]);
        }
    }
    Ok(out)
}

/// skip opening letters stranded over 0.8 s away from the rest of the line
fn onset(frames: &[usize]) -> usize {
    let head = &frames[..frames.len().min(5)];
    let gap = head.windows(2).rposition(|w| w[1] - w[0] > 40);
    head[gap.map_or(0, |i| i + 1)]
}

fn to_lrc(text: &str, lp: &[f32]) -> Res<String> {
    let (mut lines, mut want, mut breaks) = (Vec::new(), Vec::new(), vec![true]);
    for line in text.lines().map(str::trim).filter(|l| !(l.contains('[') && l.contains(']'))) {
        let ids = tokens(line);
        if ids.is_empty() {
            continue;
        }
        lines.push((want.len(), ids.len(), line));
        breaks.extend((1..=ids.len()).map(|i| i == ids.len()));
        want.extend(ids);
    }
    let first = viterbi(lp, &want, &breaks)?;
    Ok(lines
        .iter()
        .map(|&(at, len, line)| {
            let cs = onset(&first[at..at + len]) * 2;
            format!("[{:02}:{:02}.{:02}]{line}\n", cs / 6000, cs / 100 % 60, cs % 100)
        })
        .collect())
}

pub fn align(model: &Path, audio: &Path, text: &str) -> Res<String> {
    let pcm = decode(audio)?;
    to_lrc(text, &emissions(model, &pcm)?)
}

#[cfg(test)]
#[test]
fn finds_lines() {
    let mut lp = vec![-9.0f32; 600 * SIZE];
    for t in 0..600 {
        lp[t * SIZE] = -0.1;
    }
    for (frame, c) in [(100, 'd'), (101, 'a'), (400, 'n'), (401, 'e'), (402, 't')] {
        lp[frame * SIZE] = -9.0;
        lp[frame * SIZE + VOCAB.find(c).unwrap()] = -0.1;
    }
    assert_eq!(to_lrc("[Verse]\nда\nнет", &lp).unwrap(), "[00:02.00]да\n[00:08.00]нет\n");
}

#[cfg(test)]
#[test]
fn ignores_stranded_letter() {
    assert_eq!(onset(&[10, 500, 503, 506, 509, 512]), 500);
    assert_eq!(onset(&[100, 104, 109, 115, 120]), 100);
}
