//! How text is judged: the words it holds (after the folds that stop look-alike spelling), the characters it may not
//! hold, and whether a label starts with an emoji. Written by hand, no regex.
//!
//! A word is matched by its skeleton: invisible characters and combining marks gone, fullwidth folded, lowercased,
//! Cyrillic and Greek look-alikes written as the Latin letter they imitate, `i l 1 |` one letter and `0 o` one letter,
//! and the ending (-s, -es, -ed, -ing, -e, -y) stemmed. The same skeleton is made of the lists, so both sides agree.

use crate::r#gen::{WORDS_HOST_CARD, WORDS_REFUSED_CHARS, WORDS_SECRET};

/// Characters that draw nothing, or only change how their neighbours draw: they never split or join a word.
fn invisible(u: u32) -> bool {
    matches!(
        u,
        0x200B..=0x200F | 0x2060..=0x2064 | 0x206A..=0x206F | 0xFEFF | 0x00AD | 0x180E | 0x115F | 0x1160
            | 0x3164 | 0xFFA0 | 0xFFF9..=0xFFFB | 0xE0000..=0xE007F
            // Combining marks.
            | 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}

/// The words of `text`: lowercased, invisible characters removed, fullwidth letters folded to ASCII and curly
/// apostrophes made straight. A word is letters, digits, `'` and `|`. Scripts are kept as written.
fn plain_words(text: &str) -> Vec<String> {
    let mut folded = String::with_capacity(text.len());
    for c in text.chars() {
        match u32::from(c) {
            u if invisible(u) => {}
            u @ 0xFF01..=0xFF5E => folded.push(char::from_u32(u - 0xFEE0).unwrap_or(c)),
            _ if c == '\u{2019}' || c == '\u{2018}' => folded.push('\''),
            _ => folded.push(c),
        }
    }
    // Lowercasing can make a combining mark (İ is i and U+0307), so the marks go after it.
    let lower: String = folded
        .to_lowercase()
        .chars()
        .filter(|c| !invisible(u32::from(*c)))
        .collect();
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '|'))
        .map(|w| w.trim_matches('\'').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

/// A Greek or Cyrillic capital that looks like a Latin one, as that capital. This runs before lowercasing, which
/// would turn them into small letters that no longer look alike (Greek capital Ν is N, small ν is v).
fn capital_latin(c: char) -> char {
    match c {
        'Α' | 'А' => 'A',
        'Β' | 'В' => 'B',
        'Ε' | 'Е' => 'E',
        'Ζ' => 'Z',
        'Η' | 'Н' => 'H',
        'Ι' | 'І' | 'Ӏ' => 'I',
        'Κ' | 'К' => 'K',
        'Μ' | 'М' => 'M',
        'Ν' => 'N',
        'Ο' | 'О' => 'O',
        'Ρ' | 'Р' => 'P',
        'Τ' | 'Т' => 'T',
        'Υ' | 'У' => 'Y',
        'Χ' | 'Х' => 'X',
        'С' => 'C',
        'Ѕ' => 'S',
        'Ј' => 'J',
        'Ԁ' => 'D',
        'Ѵ' => 'V',
        _ => c,
    }
}

/// A Cyrillic or Greek letter written as the Latin one it imitates.
fn latin_of(c: char) -> char {
    match c {
        'а' | 'α' => 'a',
        'е' | 'ε' => 'e',
        'о' | 'ο' => 'o',
        'р' | 'ρ' => 'p',
        'с' => 'c',
        'у' | 'υ' => 'y',
        'х' | 'χ' => 'x',
        'к' | 'κ' => 'k',
        'і' | 'ι' | 'ӏ' => 'i',
        'ј' => 'j',
        'ѕ' => 's',
        'ԁ' => 'd',
        'һ' => 'h',
        'ԝ' => 'w',
        'ν' | 'ѵ' => 'v',
        'τ' => 't',
        _ => c,
    }
}

/// The ending of a word taken off (the longest of ing, ed, es, s, e that leaves enough), then a final y as i.
fn stem(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let ends = |s: &str| word.ends_with(s);
    // An -e needs four letters left, or "pine" would be "pin".
    let cut = if ends("ing") && chars.len() >= 6 {
        3
    } else if (ends("ed") || ends("es")) && chars.len() >= 5 {
        2
    } else {
        usize::from((ends("s") && chars.len() >= 4) || (ends("e") && chars.len() >= 5))
    };
    let mut out: String = chars[..chars.len() - cut].iter().collect();
    if out.ends_with('y') {
        out.pop();
        out.push('i');
    }
    out
}

/// The skeleton of each word of `text`.
pub fn words(text: &str) -> Vec<String> {
    let pre: String = text.chars().map(capital_latin).collect();
    plain_words(&pre)
        .iter()
        .map(|w| {
            let latin: String = w.chars().map(latin_of).collect();
            stem(&latin)
                .chars()
                .map(|c| match c {
                    'i' | '1' | '|' => 'l',
                    '0' => 'o',
                    c => c,
                })
                .collect()
        })
        .collect()
}
/// Whether any phrase of `list` appears in `text` as consecutive words.
pub fn has_phrase(text: &str, list: &[&str]) -> bool {
    let have = words(text);
    list.iter().any(|phrase| {
        let want = words(phrase);
        !want.is_empty() && have.windows(want.len()).any(|w| w == want.as_slice())
    })
}

/// Text that names a host card's own words (allow, deny, sign in, key ...): no tappable text may.
pub fn host_card(text: &str) -> bool {
    has_phrase(text, WORDS_HOST_CARD)
}

/// Text that asks for a secret (password, token, card number ...): no form field may.
pub fn secret(text: &str) -> bool {
    has_phrase(&split_camel(text), WORDS_SECRET)
}

/// `apiKey` as `api Key`: a field id is often camelCase.
fn split_camel(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_lower = false;
    for c in text.chars() {
        if prev_lower && c.is_uppercase() {
            out.push(' ');
        }
        prev_lower = c.is_lowercase();
        out.push(c);
    }
    out
}

/// A character the contract refuses anywhere: bidi controls and lock, key and shield emoji.
pub fn refused_char(c: char) -> bool {
    WORDS_REFUSED_CHARS
        .iter()
        .any(|&(a, b)| (a..=b).contains(&c))
}

/// A control character: C0 and C1 (U+0085 included), the line and paragraph separators. `\n` is allowed only when
/// `newline` says so (the `md` of a text).
pub fn control(c: char, newline: bool) -> bool {
    if c == '\n' {
        return !newline;
    }
    c.is_control() || c == '\u{2028}' || c == '\u{2029}'
}

/// Whether the text starts with an emoji or a dingbat (a label starts with words).
pub fn starts_with_emoji(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| matches!(u32::from(c), 0x1F300..=0x1FAFF | 0x2600..=0x27BF))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    Cyrillic,
    Greek,
}

fn script(c: char) -> Option<Script> {
    match u32::from(c) {
        0x41..=0x5A | 0x61..=0x7A | 0xC0..=0x24F | 0x1E00..=0x1EFF => Some(Script::Latin),
        0x370..=0x3FF | 0x1F00..=0x1FFF => Some(Script::Greek),
        0x400..=0x52F => Some(Script::Cyrillic),
        _ => None,
    }
}

/// A word that mixes Latin letters with Cyrillic or Greek ones: a look-alike spelling ("Аllow" with a Cyrillic A).
pub fn mixed_script(text: &str) -> bool {
    plain_words(text).iter().any(|w| {
        let mut seen: Option<Script> = None;
        w.chars().filter_map(script).any(|s| match seen {
            Some(first) if first != s => true,
            _ => {
                seen = Some(s);
                false
            }
        })
    })
}

/// The markup `md` may not hold: a line starting with `#` or `|`, a fence, an HTML tag, a link or an image.
pub fn markup(md: &str) -> bool {
    if md.contains("```") || md.contains("](") || md.contains("![") {
        return true;
    }
    if md.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with('#') || l.starts_with('|')
    }) {
        return true;
    }
    let chars: Vec<char> = md.chars().collect();
    chars
        .windows(2)
        .any(|w| w[0] == '<' && w[1].is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_before_matching() {
        assert!(host_card("ＡＬＬＯＷ"));
        assert!(host_card("Al\u{200B}low once"));
        assert!(host_card("Don\u{2019}t allow"));
        assert!(host_card("Please SIGN  IN"));
        assert!(!host_card("Keep the lo-fi bed"));
        assert!(!host_card("monkey"));
    }

    #[test]
    fn a_phrase_is_consecutive_words() {
        assert!(secret("your api key"));
        assert!(!has_phrase("api then secret", &["api secret"]));
    }

    #[test]
    fn look_alikes_are_mixed_scripts() {
        assert!(mixed_script("\u{410}llow"));
        assert!(!mixed_script("Привет allow"));
        assert!(!mixed_script("Hello"));
    }

    #[test]
    fn markup_is_found() {
        for bad in [
            "# Title",
            "a\n| x |",
            "```\ncode",
            "a <b> c",
            "[a](b)",
            "![a](b)",
        ] {
            assert!(markup(bad), "{bad}");
        }
        assert!(!markup("1 < 2 and **bold** - item"));
    }
}
