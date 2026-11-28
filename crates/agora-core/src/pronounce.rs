//! Rewrites text into words the voice can say. The voice skips any word missing from its dictionary, so
//! before text is spoken: listed pronunciations are applied, numbers and symbols become words, acronyms are spelled,
//! camelCase and compound words are split into known words, and anything left is spelled letter by letter (and
//! reported). Only the spoken text changes; the transcript keeps Claude's words.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

/// Pronunciations shipped with the app for common technical terms.
pub const TECH_TERMS: &str = include_str!("pronounce/tech-terms.txt");

pub struct Pronouncer {
    known: HashSet<String>,
    overrides: HashMap<String, String>,
}

/// The rewritten text, and words that had to be spelled out because nothing else worked.
#[derive(Debug, PartialEq)]
pub struct Spoken {
    pub text: String,
    pub spelled: Vec<String>,
}

/// Parses "word = spoken words" lines (`#` comments and blank lines ignored). Later lines win.
pub fn parse_overrides(text: &str) -> HashMap<String, String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(w, s)| (w.trim().to_lowercase(), s.trim().to_string()))
        .filter(|(w, s)| !w.is_empty() && !s.is_empty())
        .collect()
}

static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?x)
        (?P<abbr>\b(?:e\.g\.|i\.e\.))
      | (?P<ord>\b\d+(?:st|nd|rd|th)\b)
      | (?P<sci>\b\d+(?:\.\d+)?[eE][-+]?\d+\b)
      | (?P<num>\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?)(?P<pct>%)?
      | (?P<word>[A-Za-z][A-Za-z0-9]*(?:'[A-Za-z]+)?)
      | (?P<sym>[%&+=])",
    )
    .unwrap()
});

impl Pronouncer {
    /// `known`: the voice's dictionary words (lowercase). `overrides`: "word = spoken" lines; the built-in technical
    /// terms come first, then `user_overrides`, which can replace them.
    pub fn new(known: HashSet<String>, user_overrides: &str) -> Self {
        let mut overrides = parse_overrides(TECH_TERMS);
        overrides.extend(parse_overrides(user_overrides));
        Self { known, overrides }
    }

    /// Reads the words of a sherpa-onnx lexicon file (first column of each line).
    pub fn from_lexicon(path: &Path, user_overrides: &str) -> std::io::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        let known = text.lines().filter_map(|l| l.split_whitespace().next()).map(str::to_lowercase).collect();
        Ok(Self::new(known, user_overrides))
    }

    fn is_known(&self, w: &str) -> bool {
        self.known.contains(&w.to_lowercase())
    }

    pub fn speakable(&self, text: &str) -> Spoken {
        let mut spelled = Vec::new();
        let mut out = String::with_capacity(text.len() + 16);
        let mut last = 0;
        for c in TOKEN.captures_iter(text) {
            let m = c.get(0).unwrap();
            out.push_str(&text[last..m.start()]);
            last = m.end();
            let said = if let Some(a) = c.name("abbr") {
                if a.as_str().starts_with('e') { "for example".into() } else { "that is".into() }
            } else if let Some(o) = c.name("ord") {
                let s = o.as_str();
                ordinal(&number_words(&s[..s.len() - 2]))
            } else if let Some(s) = c.name("sci") {
                let (mant, exp) = s.as_str().split_once(['e', 'E']).unwrap();
                let exp_words = match exp.strip_prefix('-') {
                    Some(e) => format!("minus {}", number_words(e)),
                    None => number_words(exp.trim_start_matches('+')),
                };
                format!("{} e {exp_words}", number_words(mant))
            } else if let Some(n) = c.name("num") {
                let mut s = spoken_number(n.as_str());
                if c.name("pct").is_some() {
                    s.push_str(" percent");
                }
                s
            } else if let Some(w) = c.name("word") {
                self.word(w.as_str(), &mut spelled)
            } else {
                match c.name("sym").unwrap().as_str() {
                    "%" => "percent",
                    "&" => "and",
                    "+" => "plus",
                    _ => "equals",
                }
                .into()
            };
            out.push_str(&said);
        }
        out.push_str(&text[last..]);
        Spoken { text: out, spelled }
    }

    fn word(&self, w: &str, spelled: &mut Vec<String>) -> String {
        let lower = w.to_lowercase();
        if let Some(s) = self.overrides.get(&lower) {
            return s.clone();
        }
        if self.is_known(w) {
            return w.to_string();
        }
        // Possessive or plural with an apostrophe: model's, GPU's.
        if let Some(base) = w.strip_suffix("'s").or_else(|| w.strip_suffix("'S")) {
            return self.with_s(&self.word(base, spelled));
        }
        // Plural acronym: GPUs, APIs.
        if let Some(stem) = w.strip_suffix('s')
            && stem.len() >= 2
            && stem.chars().all(|c| c.is_ascii_uppercase())
        {
            return self.with_s(&spell(stem));
        }
        // Letters and digits mixed: H100, GPT4 (k8s-style names belong in the pronunciation list).
        if w.chars().any(|c| c.is_ascii_digit()) {
            return split_runs(w, |c| c.is_ascii_digit())
                .iter()
                .map(|part| {
                    if part.chars().all(|c| c.is_ascii_digit()) { spoken_number(part) } else { self.word(part, spelled) }
                })
                .collect::<Vec<_>>()
                .join(" ");
        }
        // Acronym: GPU, LLM.
        if w.len() >= 2 && w.chars().all(|c| c.is_ascii_uppercase()) {
            return spell(w);
        }
        // camelCase / PascalCase: PyTorch-like names not in the list, SwiftUI, XMLParser.
        let parts = camel_parts(w);
        if parts.len() > 1 {
            return parts.iter().map(|p| self.word(p, spelled)).collect::<Vec<_>>().join(" ");
        }
        // Compound of known words: microservices, backpropagation.
        if let Some(parts) = self.compound(&lower) {
            return parts.join(" ");
        }
        spelled.push(w.to_string());
        spell(w)
    }

    /// Adds a plural/possessive "s" to the last word of `said`, in a form the voice knows.
    fn with_s(&self, said: &str) -> String {
        let (head, last) = said.rsplit_once(' ').map_or(("", said), |(h, l)| (h, l));
        let last = [format!("{last}'s"), format!("{last}s")].into_iter().find(|c| self.is_known(c)).unwrap_or(last.to_string());
        if head.is_empty() { last } else { format!("{head} {last}") }
    }

    /// Splits a lowercase word into two or three known words of at least three letters, preferring fewer parts and a
    /// longer first part.
    fn compound(&self, w: &str) -> Option<Vec<String>> {
        const MIN: usize = 3;
        if !w.is_ascii() || w.len() < 2 * MIN {
            return None;
        }
        for i in (MIN..=w.len() - MIN).rev() {
            if self.known.contains(&w[..i]) && self.known.contains(&w[i..]) {
                return Some(vec![w[..i].into(), w[i..].into()]);
            }
        }
        for i in (MIN..=w.len() - 2 * MIN).rev() {
            if !self.known.contains(&w[..i]) {
                continue;
            }
            for j in (i + MIN..=w.len() - MIN).rev() {
                if self.known.contains(&w[i..j]) && self.known.contains(&w[j..]) {
                    return Some(vec![w[..i].into(), w[i..j].into(), w[j..].into()]);
                }
            }
        }
        None
    }
}

/// "GPU" → "G P U".
fn spell(w: &str) -> String {
    w.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase().to_string()).collect::<Vec<_>>().join(" ")
}

/// Splits where `pred` changes: "H100" → ["H", "100"].
fn split_runs(w: &str, pred: impl Fn(char) -> bool) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut prev = None;
    for c in w.chars() {
        let p = pred(c);
        if prev == Some(p) {
            parts.last_mut().unwrap().push(c);
        } else {
            parts.push(c.to_string());
        }
        prev = Some(p);
    }
    parts
}

/// "PyTorch" → [Py, Torch]; "XMLParser" → [XML, Parser]; "iOS" → [i, OS].
fn camel_parts(w: &str) -> Vec<String> {
    let chars: Vec<char> = w.chars().collect();
    let mut parts = vec![String::new()];
    for (i, &c) in chars.iter().enumerate() {
        let boundary = i > 0
            && c.is_ascii_uppercase()
            && (chars[i - 1].is_ascii_lowercase()
                || (chars[i - 1].is_ascii_uppercase() && chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase())));
        if boundary {
            parts.push(String::new());
        }
        parts.last_mut().unwrap().push(c);
    }
    parts
}

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

fn under_thousand(n: u64) -> String {
    let mut parts = Vec::new();
    if n >= 100 {
        parts.push(format!("{} hundred", ONES[(n / 100) as usize]));
    }
    let r = n % 100;
    if r >= 20 {
        parts.push(if r.is_multiple_of(10) { TENS[(r / 10) as usize].into() } else { format!("{} {}", TENS[(r / 10) as usize], ONES[(r % 10) as usize]) });
    } else if r > 0 || parts.is_empty() {
        parts.push(ONES[r as usize].into());
    }
    parts.join(" ")
}

/// Whole number in words; digits one by one if it is too long to be a quantity.
fn number_words(digits: &str) -> String {
    let Ok(mut n) = digits.parse::<u64>() else { return digit_by_digit(digits) };
    if digits.len() > 1 && digits.starts_with('0') || n >= 1_000_000_000_000_000 {
        return digit_by_digit(digits);
    }
    if n == 0 {
        return "zero".into();
    }
    let mut groups = Vec::new();
    for scale in ["", "thousand", "million", "billion", "trillion"] {
        let g = n % 1000;
        if g > 0 {
            groups.push(if scale.is_empty() { under_thousand(g) } else { format!("{} {scale}", under_thousand(g)) });
        }
        n /= 1000;
        if n == 0 {
            break;
        }
    }
    groups.reverse();
    groups.join(" ")
}

fn digit_by_digit(digits: &str) -> String {
    digits.chars().filter_map(|c| c.to_digit(10)).map(|d| ONES[d as usize]).collect::<Vec<_>>().join(" ")
}

/// A number as written: "1,000" → "one thousand", "0.5" → "zero point five", "2024" → "twenty twenty four".
fn spoken_number(s: &str) -> String {
    let s = s.replace(',', "");
    if let Some((int, frac)) = s.split_once('.') {
        return format!("{} point {}", number_words(int), digit_by_digit(frac));
    }
    // Years read in pairs: 1969 → nineteen sixty nine, 2024 → twenty twenty four (2000–2009 stay "two thousand ...").
    if s.len() == 4
        && let Ok(y) = s.parse::<u64>()
        && (1100..=2099).contains(&y)
        && !(2000..=2009).contains(&y)
    {
        let (hi, lo) = (y / 100, y % 100);
        return match lo {
            0 => format!("{} hundred", under_thousand(hi)),
            1..=9 => format!("{} oh {}", under_thousand(hi), ONES[lo as usize]),
            _ => format!("{} {}", under_thousand(hi), under_thousand(lo)),
        };
    }
    number_words(&s)
}

/// "twenty one" → "twenty first".
fn ordinal(words: &str) -> String {
    let (head, last) = words.rsplit_once(' ').map_or(("", words), |(h, l)| (h, l));
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        l if l.ends_with('y') => format!("{}ieth", &l[..l.len() - 1]),
        l => format!("{l}th"),
    };
    if head.is_empty() { last } else { format!("{head} {last}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small stand-in for the voice's dictionary.
    fn pronouncer() -> Pronouncer {
        let words = "a b c d e f g h i j k l m n o p q r s t u v w x y z u's a's l's \
            use rank learning rate of or about steps in it's the model models micro services back propagation hugging \
            face web assembly swift parser torch is our new on server and an this my name hello pie test";
        Pronouncer::new(words.split_whitespace().map(String::from).collect(), "")
    }

    fn say(text: &str) -> String {
        pronouncer().speakable(text).text
    }

    #[test]
    fn numbers_and_symbols_become_words() {
        assert_eq!(say("Use rank 16."), "Use rank sixteen.");
        assert_eq!(say("a rate of 2e-4 or 0.5"), "a rate of two e minus four or zero point five");
        assert_eq!(say("about 30% of 1,000 steps in 2024"), "about thirty percent of one thousand steps in twenty twenty four");
        assert_eq!(say("in 1969 and 2005 and 1900"), "in nineteen sixty nine and two thousand five and nineteen hundred");
        assert_eq!(say("the 21st and 3rd"), "the twenty first and third");
        assert_eq!(say("1234567"), "one million two hundred thirty four thousand five hundred sixty seven");
        assert_eq!(say("a & b + c = d"), "a and b plus c equals d");
        assert_eq!(say("e.g. this"), "for example this");
    }

    #[test]
    fn listed_words_acronyms_and_plurals() {
        assert_eq!(say("JSON on Kubernetes"), "jay sun on coo burr net ease");
        assert_eq!(say("the GPU and LLM"), "the G P U and L L M");
        assert_eq!(say("our GPUs"), "our G P U's");
        assert_eq!(say("the model's rank"), "the models rank");
        assert_eq!(say("the H100"), "the H one hundred");
    }

    #[test]
    fn camel_case_and_compounds_split_into_known_words() {
        assert_eq!(say("SwiftUI"), "Swift U I");
        assert_eq!(say("XMLParser"), "X M L Parser");
        assert_eq!(say("microservices and backpropagation"), "micro services and back propagation");
        assert_eq!(say("HuggingFace"), "hugging face");
    }

    #[test]
    fn unknown_words_are_spelled_and_reported_never_dropped() {
        let s = pronouncer().speakable("Hello Zxq.");
        assert_eq!(s.text, "Hello Z X Q.");
        assert_eq!(s.spelled, vec!["Zxq"]);
    }

    #[test]
    fn user_overrides_win() {
        let p = Pronouncer::new(["my", "name", "is", "shiv", "on"].map(String::from).into(), "Siobhan = shiv on\njson = J S O N");
        assert_eq!(p.speakable("Siobhan").text, "shiv on");
        assert_eq!(p.speakable("JSON").text, "J S O N");
    }

    /// With the real Kokoro dictionary (skipped if the model isn't downloaded): every word from the step 1 check comes
    /// out sayable, and every listed pronunciation uses only known words.
    #[test]
    fn real_dictionary_covers_the_technical_words() {
        let Some(paths) = crate::assets::Paths::default_for_user() else { return };
        let lexicon = paths.models().join("kokoro-multi-lang-v1_0/lexicon-us-en.txt");
        if !lexicon.exists() {
            eprintln!("skipped: no Kokoro lexicon at {}", lexicon.display());
            return;
        }
        let p = Pronouncer::from_lexicon(&lexicon, "").unwrap();
        for (word, spoken) in &p.overrides {
            for w in spoken.split_whitespace() {
                assert!(p.is_known(w), "'{word} = {spoken}': '{w}' is not in the dictionary");
            }
        }
        let missing = "PyTorch TensorFlow Kubernetes GPU API JSON backpropagation microservices Postgres Redis LLM GPT \
                       Gradle WebAssembly NumPy sklearn HuggingFace CUDA ONNX UniFFI GTK";
        let s = p.speakable(missing);
        assert!(s.spelled.is_empty(), "spelled out: {:?}", s.spelled);
        for w in s.text.split_whitespace() {
            assert!(p.is_known(w), "'{w}' would be skipped (from: {})", s.text);
        }
    }
}
