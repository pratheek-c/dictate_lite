//! Transcript post-processing: light filler removal and formatting.

/// Clean up a raw transcript based on the user's preferences.
pub fn finish_transcript(raw: &str, clean_filler: bool, smart_format: bool) -> String {
    let mut text = raw.trim().to_string();

    if clean_filler {
        text = remove_filler_words(&text);
    }
    if smart_format {
        text = collapse_whitespace(&text);
        text = capitalize_first(&text);
    }

    text.trim().to_string()
}

fn remove_filler_words(text: &str) -> String {
    const FILLERS: &[&str] = &["um", "uh", "erm", "hmm", "mm", "ah"];
    let mut out: Vec<String> = Vec::new();

    for word in text.split_whitespace() {
        // Strip surrounding punctuation so "uh," and "...um." are recognised,
        // but keep words that merely contain those letters ("umber").
        let core: String = word
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_ascii_lowercase();

        if FILLERS.contains(&core.as_str()) {
            continue;
        }
        out.push(word.to_string());
    }

    // Joining after removals can leave doubled or dangling punctuation.
    tidy_punctuation(&out.join(" "))
}

/// Collapse duplicated punctuation (e.g. `, ,`) left behind by filler removal.
fn tidy_punctuation(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_was_punct = false;

    for ch in text.chars() {
        let is_punct = matches!(ch, ',' | '.' | '!' | '?');
        if is_punct {
            if prev_was_punct {
                continue;
            }
            prev_was_punct = true;
        } else if !ch.is_whitespace() {
            prev_was_punct = false;
        }
        out.push(ch);
    }

    let trimmed = out.trim_start_matches([',', '.', ' ']);
    trimmed.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out
}

fn capitalize_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_standalone_fillers() {
        assert_eq!(finish_transcript("um so i think, uh, yes", true, true), "So i think, yes");
    }

    #[test]
    fn keeps_words_containing_filler_letters() {
        assert_eq!(finish_transcript("umber and humble", true, false), "umber and humble");
    }

    #[test]
    fn formats_whitespace_and_case() {
        assert_eq!(finish_transcript("  hello   world  ", false, true), "Hello world");
    }
}
