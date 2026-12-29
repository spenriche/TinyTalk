use crate::settings::Replacement;

pub fn apply(text: &str, custom_words: &[String], replacements: &[Replacement], fillers: bool, append_space: bool) -> String {
    let mut out = text.trim().to_string();
    if fillers {
        out = remove_fillers(&out);
    }
    if !custom_words.is_empty() {
        out = apply_custom_words(&out, custom_words);
    }
    for r in replacements {
        out = replace_phrase(&out, &r.from, &r.to);
    }
    out = collapse_spaces(&out);
    if append_space && !out.is_empty() && !out.ends_with(' ') {
        out.push(' ');
    }
    out
}

fn remove_fillers(text: &str) -> String {
    const FILLERS: &[&str] = &["um", "uh", "erm", "er", "ah", "hmm", "mm"];
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let bare: String = word
            .chars()
            .filter(|c| c.is_alphabetic())
            .flat_map(|c| c.to_lowercase())
            .collect();
        if FILLERS.iter().any(|f| *f == bare) {
            continue;
        }
        out.push(word);
    }
    out.join(" ")
}

fn apply_custom_words(text: &str, words: &[String]) -> String {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.is_empty() {
        return text.to_string();
    }
    let mut used = vec![false; tokens.len()];
    let mut replace_at: Vec<Option<(usize, String)>> = vec![None; tokens.len()];

    // Longer custom words first so "Chat GPT" wins over "GPT" when both exist.
    let mut ordered: Vec<&String> = words.iter().filter(|w| !w.trim().is_empty()).collect();
    ordered.sort_by_key(|w| std::cmp::Reverse(w.len()));

    for custom in ordered {
        let key = match_key(custom);
        if key.is_empty() {
            continue;
        }
        // "TinyTalk" should also match the spoken split "tiny talk".
        let max_n = custom.split_whitespace().count().max(3).min(tokens.len());
        let mut i = 0;
        while i < tokens.len() {
            let mut matched = 0usize;
            for n in (1..=max_n).rev() {
                if i + n > tokens.len() || (i..i + n).any(|k| used[k]) {
                    continue;
                }
                let candidate = tokens[i..i + n].join(" ");
                let cand_key = match_key(&candidate);
                if cand_key == key || close_enough(&cand_key, &key) {
                    matched = n;
                    break;
                }
            }
            if matched > 0 {
                for k in i..i + matched {
                    used[k] = true;
                }
                let punct = trailing_punct(tokens[i + matched - 1]);
                replace_at[i] = Some((matched, format!("{custom}{punct}")));
                i += matched;
            } else {
                i += 1;
            }
        }
    }

    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        if let Some((n, text)) = &replace_at[i] {
            out.push(text.clone());
            i += n;
        } else if used[i] {
            i += 1;
        } else {
            out.push(tokens[i].to_string());
            i += 1;
        }
    }
    out.join(" ")
}

fn close_enough(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if !a.chars().all(|c| c.is_ascii_alphanumeric()) || !b.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let dist = levenshtein(a, b);
    let limit = if b.len() <= 4 { 1 } else if b.len() <= 8 { 2 } else { 3 };
    dist > 0 && dist <= limit
}

fn match_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn trailing_punct(word: &str) -> String {
    word.chars()
        .rev()
        .take_while(|c| matches!(c, '.' | ',' | '!' | '?' | ';' | ':'))
        .collect::<String>()
        .chars()
        .rev()
        .collect()
}

fn replace_phrase(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return text.to_string();
    }
    let lower = text.to_lowercase();
    let needle = from.to_lowercase();
    let mut out = String::new();
    let mut i = 0;
    let bytes = text.as_bytes();
    let lower_b = lower.as_bytes();
    while i < text.len() {
        if lower_b[i..].starts_with(needle.as_bytes()) && boundary(text, i, from.len()) {
            out.push_str(to);
            i += from.len();
        } else {
            let ch = text[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
        let _ = bytes;
    }
    out
}

fn boundary(text: &str, start: usize, len: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[start + len..].chars().next();
    let edge = |c: Option<char>| c.map(|c| !c.is_alphanumeric()).unwrap_or(true);
    edge(before) && edge(after)
}

fn collapse_spaces(text: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !space && !out.is_empty() {
                out.push(' ');
                space = true;
            }
        } else {
            space = false;
            out.push(ch);
        }
    }
    out.trim_end().to_string()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == cb { 0 } else { 1 };
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

pub fn join_words(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for w in words {
        if w.text == "\n" || w.text == "\n\n" {
            if !out.ends_with('\n') {
                out.push_str(&w.text);
            }
            continue;
        }
        if !out.is_empty() && !w.join && !out.ends_with('\n') && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_word_and_filler() {
        let words = vec!["TinyTalk".into()];
        let out = apply("um tiny talk works", &words, &[], true, false);
        assert_eq!(out, "TinyTalk works");
    }

    #[test]
    fn replacement() {
        let reps = vec![Replacement {
            from: "gonna".into(),
            to: "going to".into(),
        }];
        let out = apply("I gonna go", &[], &reps, false, true);
        assert_eq!(out, "I going to go ");
    }
}
