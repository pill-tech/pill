//! What read aloud makes of text and of audio ([`crate::tts`]): a text cut
//! into pieces a voice speaks one at a time, and the 16-bit PCM in a WAV as
//! it comes, whole or still being written.

/// Pieces a text is cut into: the first short, so the first sound comes
/// soon, the rest longer.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub first: usize,
    pub rest: usize,
}

/// `text` cut into pieces of whole sentences, in order, each at most `cut`
/// says in bytes: a sentence longer than that is cut between words, and one
/// with no space at a character. Control characters and runs of spaces are
/// one space. A piece with nothing to say in it (no letter, no digit: a
/// runner refuses one) is left out.
pub fn pieces(text: &str, cut: Cut) -> Vec<String> {
    let mut made: Vec<String> = Vec::new();
    let mut piece = String::new();
    for paragraph in text.split(['\n', '\r']) {
        // A character some runners take for the end of an argument, or a
        // terminal's: never passed on.
        let plain: String = paragraph.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
        for sentence in sentences(&plain) {
            let mut sentence = sentence.trim();
            while !sentence.is_empty() {
                let most = if made.is_empty() { cut.first } else { cut.rest }.max(4);
                let joined = piece.len() + usize::from(!piece.is_empty()) + sentence.len();
                if joined <= most {
                    if !piece.is_empty() {
                        piece.push(' ');
                    }
                    piece.push_str(sentence);
                    break;
                }
                if !piece.is_empty() {
                    close(&mut made, &mut piece);
                    continue;
                }
                let at = &sentence[..sentence.floor_char_boundary(most)];
                let at = at.rfind(' ').filter(|at| *at > 0).unwrap_or(at.len());
                piece.push_str(&sentence[..at]);
                sentence = sentence[at..].trim_start();
                close(&mut made, &mut piece);
            }
        }
        // A paragraph's end is a pause: never run on into the next.
        if !piece.is_empty() {
            if piece.ends_with(|c: char| c.is_alphanumeric()) {
                piece.push('.');
            }
            // The first piece goes as it is; later ones gather paragraphs.
            if made.is_empty() {
                close(&mut made, &mut piece);
            }
        }
    }
    close(&mut made, &mut piece);
    made
}

fn close(made: &mut Vec<String>, piece: &mut String) {
    let piece = std::mem::take(piece);
    if piece.chars().any(char::is_alphanumeric) {
        made.push(piece);
    }
}

/// A line's sentences, each with what ends it: after `.`, `!`, `?` or `…`
/// (and any closing quote or bracket) where a space follows, or a full-width
/// one anywhere.
fn sentences(line: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut from = 0;
    let mut ended = false;
    for (at, c) in line.char_indices() {
        if ended && c == ' ' {
            found.push(&line[from..at]);
            (from, ended) = (at + 1, false);
        } else if matches!(c, '。' | '！' | '？') {
            let end = at + c.len_utf8();
            found.push(&line[from..end]);
            (from, ended) = (end, false);
        } else if matches!(c, '.' | '!' | '?' | '…' | '؟' | '।') {
            ended = true;
        } else if !matches!(c, '"' | '\'' | ')' | ']' | '”' | '’' | '»') {
            ended = false;
        }
    }
    if from < line.len() {
        found.push(&line[from..]);
    }
    found
}

/// The language a text is most likely in, as Supertonic names it: by its
/// script, English by its commonest words, and `na` (the model's own word
/// for one not told) for any other in Latin letters.
pub fn language_of(text: &str) -> &'static str {
    let mut counts = [0usize; 7];
    const SCRIPTS: [&str; 7] = ["ko", "ja", "ar", "el", "hi", "ru", ""];
    for c in text.chars().filter(|c| c.is_alphabetic()) {
        let script = match c as u32 {
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => 0,
            0x3040..=0x30FF => 1,
            0x0600..=0x06FF | 0x0750..=0x077F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => 2,
            0x0370..=0x03FF | 0x1F00..=0x1FFF => 3,
            0x0900..=0x097F => 4,
            0x0400..=0x04FF => 5,
            _ => 6,
        };
        counts[script] += 1;
    }
    let most = (0..counts.len()).max_by_key(|at| (counts[*at], *at)).unwrap_or(6);
    match SCRIPTS[most] {
        "ru" if text.contains(['і', 'ї', 'є', 'ґ', 'І', 'Ї', 'Є', 'Ґ']) => "uk",
        "" => {
            const COMMON: [&str; 16] = ["the", "and", "is", "are", "of", "to", "you", "that", "this", "it", "with", "for", "was", "have", "hello", "your"];
            let english = text.split(|c: char| !c.is_alphanumeric()).any(|word| COMMON.iter().any(|common| word.eq_ignore_ascii_case(common)));
            if english { "en" } else { "na" }
        }
        script => script,
    }
}

/// The most bytes read for a WAV's own header, and what comes before it.
const HEAD_MOST: usize = 1 << 20;

/// The samples of a WAV, taken as its bytes come: 16-bit PCM alone.
///
/// What is before its `RIFF` is passed over (sherpa-onnx says how far it is
/// on the same stream), as is what follows its samples.
#[derive(Debug, Default)]
pub struct WavStream {
    /// Whether it is written as it is made, its size then not known: one of
    /// 0 or near the most says so, and the rest is samples.
    streamed: bool,
    head: Vec<u8>,
    format: Option<(u32, u16)>,
    /// The samples' bytes still to come; none: to the end.
    left: Option<u64>,
}

impl WavStream {
    /// One whose size its header says.
    pub fn whole() -> WavStream {
        WavStream::default()
    }

    /// One that may have been begun before its size was known.
    pub fn streamed() -> WavStream {
        WavStream { streamed: true, ..WavStream::default() }
    }

    /// Its rate and channels, once its header was read.
    pub fn format(&self) -> Option<(u32, u16)> {
        self.format
    }

    /// The next bytes, their samples added to `out`.
    pub fn push(&mut self, bytes: &[u8], out: &mut Vec<u8>) -> Result<(), String> {
        if self.format.is_some() {
            self.samples(bytes, out);
            return Ok(());
        }
        self.head.extend_from_slice(bytes);
        let head = std::mem::take(&mut self.head);
        match header(&head)? {
            Some(found) => {
                let unsaid = self.streamed && (found.size == 0 || found.size >= 0x7FFF_0000);
                self.format = Some((found.rate, found.channels));
                self.left = (!unsaid).then_some(u64::from(found.size));
                self.samples(&head[found.at..], out);
                Ok(())
            }
            None if head.len() > HEAD_MOST => Err("the audio is not a WAV".into()),
            None => {
                self.head = head;
                Ok(())
            }
        }
    }

    fn samples(&mut self, bytes: &[u8], out: &mut Vec<u8>) {
        let take = self.left.map_or(bytes.len(), |left| bytes.len().min(usize::try_from(left).unwrap_or(usize::MAX)));
        out.extend_from_slice(&bytes[..take]);
        if let Some(left) = &mut self.left {
            *left -= take as u64;
        }
    }
}

struct Header {
    rate: u32,
    channels: u16,
    /// Where its samples begin, and how many bytes of them it says.
    at: usize,
    size: u32,
}

/// The header of the WAV in `bytes`; none while it is not all there.
fn header(bytes: &[u8]) -> Result<Option<Header>, String> {
    let Some(start) = bytes.windows(12).position(|w| &w[..4] == b"RIFF" && &w[8..] == b"WAVE") else { return Ok(None) };
    let u16_at = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let u32_at = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let mut format = None;
    let mut at = start + 12;
    while at + 8 <= bytes.len() {
        let (id, size, body) = (&bytes[at..at + 4], u32_at(at + 4), at + 8);
        if id == b"data" {
            let (rate, channels) = format.ok_or("the audio's WAV says no format")?;
            return Ok(Some(Header { rate, channels, at: body, size }));
        }
        let next = body.saturating_add(size as usize).saturating_add((size & 1) as usize);
        if next > bytes.len() {
            return Ok(None);
        }
        if id == b"fmt " {
            if size < 16 {
                return Err("the audio's WAV says no format".into());
            }
            // WAVE_FORMAT_EXTENSIBLE says the true one further on.
            let tag = if u16_at(body) == 0xFFFE && size >= 26 { u16_at(body + 24) } else { u16_at(body) };
            let (channels, rate, bits) = (u16_at(body + 2), u32_at(body + 4), u16_at(body + 14));
            if tag != 1 || bits != 16 || !(1..=2).contains(&channels) || !(8_000..=192_000).contains(&rate) {
                return Err("the audio is not 16-bit PCM of one or two channels".into());
            }
            format = Some((rate, channels));
        }
        at = next;
    }
    Ok(None)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A WAV of these samples' bytes, its header saying `size` of them.
    pub(crate) fn wav(rate: u32, channels: u16, size: u32, samples: &[u8]) -> Vec<u8> {
        let mut made = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0".to_vec();
        made.extend(channels.to_le_bytes());
        made.extend(rate.to_le_bytes());
        made.extend((rate * u32::from(channels) * 2).to_le_bytes());
        made.extend((channels * 2).to_le_bytes());
        made.extend(16u16.to_le_bytes());
        made.extend(b"data");
        made.extend(size.to_le_bytes());
        made.extend(samples);
        made
    }

    const CUT: Cut = Cut { first: 24, rest: 60 };

    #[test]
    fn a_text_is_cut_at_its_sentences_the_first_soon() {
        let text = "Hello there. This is the second one! Is this \"the third?\" Version 2.0.4 is out, e.g. today.";
        let cut = pieces(text, CUT);
        assert_eq!(cut[0], "Hello there.");
        assert_eq!(cut.join(" "), text, "nothing is lost");
        assert!(cut.iter().skip(1).all(|piece| piece.len() <= CUT.rest), "{cut:?}");
        assert!(cut.iter().any(|piece| piece.contains("2.0.4")), "{cut:?}");
        assert_eq!(pieces("你好，世界。再见！", Cut { first: 20, rest: 20 }), ["你好，世界。", "再见！"]);
    }

    #[test]
    fn a_long_sentence_is_cut_between_words_or_characters() {
        let long = "word ".repeat(40);
        let cut = pieces(&long, CUT);
        assert!(cut.iter().all(|piece| piece.len() <= CUT.rest + 1 && !piece.starts_with(' ')), "{cut:?}");
        assert_eq!(cut.join(" ").matches("word").count(), 40);
        let solid = "é".repeat(100);
        let cut = pieces(&solid, CUT);
        assert_eq!(cut.concat().matches('é').count(), 100, "{cut:?}");
    }

    /// What has no letter or digit is never given to a runner (one fails on
    /// it), nor is a control character.
    #[test]
    fn what_says_nothing_is_left_out() {
        for nothing in ["***", "--- \n ...", "", "\u{0}\u{7}", "🎉"] {
            assert!(pieces(nothing, CUT).is_empty(), "{nothing:?}");
        }
        assert_eq!(pieces("a\u{0}b\u{1b}[31mc", CUT), ["a b [31mc."]);
        assert_eq!(pieces("A title\n\nIts text.", CUT), ["A title.", "Its text."]);
    }

    #[test]
    fn a_language_is_told_by_its_script() {
        for (text, language) in [("Hello, this is it.", "en"), ("Bonjour tout le monde", "na"), ("مرحبا بالعالم", "ar"), ("안녕하세요", "ko"), ("こんにちは世界", "ja"), ("Привет, мир", "ru"), ("Привіт, світе", "uk"), ("Γειά σου", "el"), ("नमस्ते", "hi"), ("42", "na")] {
            assert_eq!(language_of(text), language, "{text}");
        }
    }

    /// A WAV's samples come out the same however its bytes come, with what
    /// a runner printed before and after it passed over.
    #[test]
    fn a_wavs_samples_are_taken_as_they_come() {
        let samples: Vec<u8> = (0..200u8).collect();
        let mut bytes = b"Progress=0.5 RIFF no\n".to_vec();
        bytes.extend(wav(24_000, 1, 200, &samples));
        bytes.extend(b"Progress=1.000");
        for step in [1, 7, 44, bytes.len()] {
            let (mut stream, mut out) = (WavStream::whole(), Vec::new());
            for part in bytes.chunks(step) {
                stream.push(part, &mut out).unwrap();
            }
            assert_eq!((stream.format(), out.as_slice()), (Some((24_000, 1)), samples.as_slice()), "{step}");
        }
    }

    /// A size of 0 is none for a whole file, and not known for a streamed
    /// one, as is one near the most.
    #[test]
    fn a_streamed_wav_goes_on_to_its_end() {
        for (size, mut stream, len) in [(0, WavStream::whole(), 0), (0, WavStream::streamed(), 100), (u32::MAX, WavStream::streamed(), 100), (40, WavStream::streamed(), 40)] {
            let mut out = Vec::new();
            stream.push(&wav(44_100, 2, size, &[7; 100]), &mut out).unwrap();
            assert_eq!(out.len(), len, "{size}");
        }
    }

    #[test]
    fn what_is_not_16_bit_pcm_is_refused() {
        let mut float = wav(24_000, 1, 8, &[0; 8]);
        float[20] = 3;
        assert!(WavStream::whole().push(&float, &mut Vec::new()).is_err());
        let mut eight = wav(24_000, 1, 8, &[0; 8]);
        eight[34] = 8;
        assert!(WavStream::whole().push(&eight, &mut Vec::new()).is_err());
        assert!(WavStream::whole().push(&vec![0; HEAD_MOST + 1], &mut Vec::new()).is_err());
        let (mut stream, mut out) = (WavStream::whole(), Vec::new());
        stream.push(b"ID3 an mp3", &mut out).unwrap();
        assert!(stream.format().is_none() && out.is_empty());
    }
}
