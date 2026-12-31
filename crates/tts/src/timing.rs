//! When each written word is said.

use crate::{Spoken, script};

/// Shares `seconds` out over the words of `text` by their length, for a voice that cannot tell.
pub(crate) fn by_length(text: &str, seconds: f64) -> Vec<Spoken> {
    let written = script::words(text);
    let size = |w: &str| w.chars().count() as f64 + 1.0;
    let total: f64 = written.iter().map(|w| size(w)).sum();
    let mut at = 0.0;
    let mut out = Vec::with_capacity(written.len());
    for word in written {
        let start = at;
        at += seconds * size(&word) / total.max(1.0);
        out.push(Spoken { word, start, end: at });
    }
    out
}

/// Gives each written word its time. `spans` are the words as they were said, and `counts` how many
/// of those each written word makes on its own. When the two do not add up (a date is said another
/// way inside a sentence) the difference is shared out, so later words stay close to their time.
#[cfg(any(feature = "kokoro", test))]
pub(crate) fn match_words(written: &[String], counts: &[usize], spans: &[(f64, f64)], seconds: f64) -> Vec<Spoken> {
    let total: usize = counts.iter().sum();
    if total == 0 || spans.is_empty() {
        return by_length(&written.join(" "), seconds);
    }
    let place = |n: usize| (n * spans.len() + total / 2) / total;
    let mut said = 0;
    let mut out = Vec::with_capacity(written.len());
    for (word, n) in written.iter().zip(counts) {
        let first = place(said).min(spans.len() - 1);
        said += n;
        let last = place(said).saturating_sub(1).clamp(first, spans.len() - 1);
        if let (Some(a), Some(b)) = (spans.get(first), spans.get(last)) {
            out.push(Spoken { word: word.clone(), start: a.0, end: b.1 });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &str) -> Vec<String> {
        script::words(text)
    }

    #[test]
    fn a_number_said_as_three_words_takes_the_time_of_all_three() {
        let spans = [(0.0, 0.2), (0.2, 0.5), (0.5, 0.7), (0.7, 1.0), (1.0, 1.4)];
        let words = match_words(&written("About 25% rest"), &[1, 3, 1], &spans, 1.5);
        let times: Vec<_> = words.iter().map(|w| (w.word.as_str(), w.start, w.end)).collect();
        assert_eq!(times, [("About", 0.0, 0.2), ("25%", 0.2, 1.0), ("rest", 1.0, 1.4)]);
    }

    #[test]
    fn words_stay_in_order_and_inside_the_audio_when_the_counts_are_wrong() {
        let spans: Vec<(f64, f64)> = (0..7).map(|i| (f64::from(i), f64::from(i) + 1.0)).collect();
        for counts in [[1, 1, 1, 1], [3, 3, 3, 3], [0, 1, 0, 9]] {
            let words = match_words(&written("one two three four"), &counts, &spans, 7.0);
            assert_eq!(words.len(), 4);
            assert!(words.windows(2).all(|w| w[0].start <= w[1].start), "{words:?}");
            assert!(words.iter().all(|w| w.start < w.end && w.end <= 7.0), "{words:?}");
        }
    }

    #[test]
    fn a_voice_that_cannot_tell_fills_the_audio_and_leaves_pauses_out() {
        let words = by_length("Hello [pause 1s] - wide world.", 4.0);
        assert_eq!(words.iter().map(|w| w.word.as_str()).collect::<Vec<_>>(), ["Hello", "wide", "world."]);
        assert!((words[2].end - 4.0).abs() < 1e-9 && words[0].start == 0.0);
        assert!(by_length("", 4.0).is_empty());
    }
}
