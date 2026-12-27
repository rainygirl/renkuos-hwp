// Compile once per operation. Regex spans are UTF-8 offsets in the original
// paragraph stream, so matching and replacing always use the same coordinates.
use super::Result;
use regex::{escape, Regex, RegexBuilder};
use std::{collections::BTreeSet, sync::OnceLock};

fn alternatives(reading: &str) -> String {
    static LEXICON: OnceLock<Vec<(&'static str, &'static str)>> = OnceLock::new();
    let words = LEXICON.get_or_init(|| {
        include_str!("hanja.txt")
            .lines()
            .filter(|s| !s.starts_with('#'))
            .filter_map(|s| {
                let (key, rest) = s.split_once(':')?;
                Some((key, rest.split(':').next()?))
            })
            .collect()
    });
    let mut matches = BTreeSet::from([escape(reading)]);
    for &(key, value) in words {
        if key == reading && !value.is_empty() {
            matches.insert(escape(value));
        }
    }
    matches.into_iter().collect::<Vec<_>>().join("|")
}

fn jamo(word: &str) -> Result<String> {
    let final_only = word.starts_with('~');
    let word = word.strip_prefix('~').unwrap_or(word);
    if word.is_empty() {
        return Err("찾을 자모를 입력하세요.".into());
    }
    let initial = "ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ";
    let medial = "ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ";
    let tail = " ㄱㄲㄳㄴㄵㄶㄷㄹㄺㄻㄼㄽㄾㄿㅀㅁㅂㅄㅅㅆㅇㅈㅊㅋㅌㅍㅎ";
    let mut pattern = String::new();
    for letter in word.chars() {
        let a = initial.chars().position(|v| v == letter);
        let b = medial.chars().position(|v| v == letter);
        let c = tail.chars().position(|v| v == letter).filter(|n| *n != 0);
        if final_only && c.is_none() {
            return Err("~ 뒤에 종성 자모를 입력하세요.".into());
        }
        if !final_only && a.is_none() && b.is_none() {
            pattern.push_str(&escape(&letter.to_string()));
            continue;
        }
        pattern.push('[');
        pattern.push(letter);
        for idx in 0..11172 {
            if if final_only {
                Some(idx % 28) == c
            } else {
                Some(idx / 588) == a || Some(idx / 28 % 21) == b
            } {
                pattern.push(char::from_u32(0xac00 + idx as u32).unwrap());
            }
        }
        pattern.push(']');
    }
    Ok(pattern)
}

pub struct Pattern {
    re: Regex,
    word: bool,
    regex_mode: bool,
}
impl Pattern {
    pub fn new(mut raw: &str) -> Result<Self> {
        let mut fold = false;
        let mut word = false;
        let mut mode = 'l';
        while let Some(prefix) = raw.get(..4) {
            match prefix {
                "(?i)" => fold = true,
                "(?w)" => word = true,
                "(?s)" | "(?g)" | "(?m)" | "(?r)" | "(?h)" | "(?j)" => {
                    mode = prefix.as_bytes()[2] as char
                }
                _ => break,
            }
            raw = &raw[4..];
            if mode == 'r' {
                break;
            }
        }
        if raw.is_empty() {
            return Err("찾을 글자를 입력하세요.".into());
        }
        if raw.len() > 16384 {
            return Err("검색어가 너무 깁니다.".into());
        }
        let text = raw.replace("\\n", "\n").replace("\\t", "\t");
        let expr = match mode {
            's' => text
                .chars()
                .filter(|c| *c != ' ' && *c != '\u{3000}')
                .map(|c| escape(&c.to_string()))
                .collect::<Vec<_>>()
                .join("[ 　]*"),
            'g' => text
                .chars()
                .map(|c| match c {
                    '?' => r"[^\s]".into(),
                    '*' => r"[^\s]*".into(),
                    _ => escape(&c.to_string()),
                })
                .collect(),
            'm' => {
                let mut choices: Vec<_> = text
                    .split([',', ';'])
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(escape)
                    .collect();
                choices.sort_by_key(|s| std::cmp::Reverse(s.len()));
                choices.join("|")
            }
            'h' => alternatives(&text),
            'j' if text.chars().count() <= 64 => jamo(&text)?,
            'j' => return Err("자소 검색은 64자까지 가능합니다.".into()),
            'r' => raw.to_string(),
            _ => escape(&text),
        };
        if expr.is_empty() {
            return Err("검색 조건을 확인하세요.".into());
        }
        let re = RegexBuilder::new(&expr)
            .case_insensitive(fold)
            .multi_line(true)
            .size_limit(4 << 20)
            .build()
            .map_err(|e| format!("찾기 조건식 오류: {e}"))?;
        Ok(Self {
            re,
            word,
            regex_mode: mode == 'r',
        })
    }
    pub fn replacement(
        &self,
        text: &str,
        start: usize,
        end: usize,
        template: &str,
    ) -> Result<String> {
        if !self.regex_mode || !template.contains('$') {
            return Ok(template.to_owned());
        }
        let captures = self
            .re
            .captures_at(text, start)
            .ok_or("검색 결과가 바뀌었습니다.")?;
        if captures.get(0).map(|m| (m.start(), m.end())) != Some((start, end)) {
            return Err("검색 위치가 바뀌었습니다.".into());
        }
        let mut result = String::new();
        captures.expand(template, &mut result);
        Ok(result)
    }
    pub fn scan(&self, text: &str, mut hit: impl FnMut(usize, usize)) {
        for found in self.re.find_iter(text) {
            if found.is_empty() {
                continue;
            }
            let (a, b) = (found.start(), found.end());
            if self.word
                && (text[..a]
                    .chars()
                    .next_back()
                    .is_some_and(|c| !c.is_whitespace())
                    || text[b..].chars().next().is_some_and(|c| !c.is_whitespace()))
            {
                continue;
            }
            hit(a, b);
        }
    }
}

#[test]
fn options() -> Result<()> {
    for (query, text, expected) in [
        (
            "(?s)보통 명사",
            "보통명사/보통  명사",
            vec!["보통명사", "보통  명사"],
        ),
        ("(?g)한*", "한 한글 대한민국", vec!["한", "한글", "한민국"]),
        ("(?g)한?", "한 한글 한글날", vec!["한글", "한글"]),
        ("(?i)(?w)abc", "abc. AbC 가나다abc", vec!["AbC"]),
        ("(?m)한,한글;표", "표와 한글", vec!["표", "한글"]),
        ("(?h)한", "韓 한 漢", vec!["韓", "한", "漢"]),
        ("(?j)ㅎㄱ", "한글 한국 호감", vec!["한글", "한국", "호감"]),
        ("(?j)~ㄴ", "한글로 쓴 글", vec!["한", "쓴"]),
        (r"(?r)^제\d+조", "제12조\n제3조", vec!["제12조", "제3조"]),
    ] {
        let mut got = vec![];
        Pattern::new(query)?.scan(text, |a, b| got.push(&text[a..b]));
        assert_eq!(got, expected, "{query}");
    }
    assert!(Pattern::new("(?r)[").is_err());
    Ok(())
}
