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
    let mut removed = 0usize;

    for word in text.split_whitespace() {
        // Strip surrounding punctuation so "uh," and "...um." are recognised,
        // but keep words that merely contain those letters ("umber").
        let core: String = word
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_ascii_lowercase();

        if FILLERS.contains(&core.as_str()) {
            removed += 1;
            continue;
        }
        out.push(word.to_string());
    }

    // Only touch punctuation when something was actually taken out; otherwise the
    // user's own formatting ("Wait…", `"quoted"`) must survive untouched.
    if removed == 0 {
        return text.to_string();
    }
    tidy_punctuation(&out.join(" "))
}

/// Collapse duplicated punctuation (e.g. `, ,`) left behind by filler removal,
/// while preserving intentional ellipses (`...`) and mixed `?!` / `!?`.
fn tidy_punctuation(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_punct: Option<char> = None;
    let mut saw_space_since_punct = false;
    let mut dot_run = 0usize;

    for ch in text.chars() {
        let is_punct = matches!(ch, ',' | '.' | '!' | '?');
        if is_punct {
            if ch == '.' && prev_punct == Some('.') && !saw_space_since_punct && dot_run < 3 {
                dot_run += 1;
                out.push(ch);
                continue;
            }
            if matches!((prev_punct, ch), (Some('?'), '!') | (Some('!'), '?'))
                && !saw_space_since_punct
            {
                prev_punct = Some(ch);
                dot_run = 0;
                out.push(ch);
                continue;
            }
            if prev_punct.is_some() {
                continue;
            }
            prev_punct = Some(ch);
            saw_space_since_punct = false;
            dot_run = usize::from(ch == '.');
            out.push(ch);
        } else if ch.is_whitespace() {
            if prev_punct.is_some() {
                saw_space_since_punct = true;
            }
            out.push(ch);
        } else {
            prev_punct = None;
            saw_space_since_punct = false;
            dot_run = 0;
            out.push(ch);
        }
    }

    // A dropped filler can leave a detached comma ("hello , world"): pull
    // punctuation back onto the preceding word.
    let joined = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cleaned = String::with_capacity(joined.len());
    for ch in joined.chars() {
        if matches!(ch, ',' | '.' | '!' | '?') && cleaned.ends_with(' ') {
            cleaned.pop();
        }
        cleaned.push(ch);
    }
    cleaned.trim_start_matches([',', '.']).trim().to_string()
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
        assert_eq!(
            finish_transcript("um so i think, uh, yes", true, true),
            "So i think, yes"
        );
    }

    #[test]
    fn keeps_words_containing_filler_letters() {
        assert_eq!(
            finish_transcript("umber and humble", true, false),
            "umber and humble"
        );
    }

    #[test]
    fn formats_whitespace_and_case() {
        assert_eq!(
            finish_transcript("  hello   world  ", false, true),
            "Hello world"
        );
    }

    #[test]
    fn preserves_ellipsis_and_mixed_punctuation() {
        assert_eq!(
            finish_transcript("Wait... um, really?!", true, true),
            "Wait... really?!"
        );
    }

    #[test]
    fn filler_only_transcript_becomes_empty() {
        assert_eq!(finish_transcript("um, uh.", true, true), "");
    }

    #[test]
    fn leaves_text_untouched_when_nothing_was_removed() {
        // Quotes, ellipses and doubled punctuation are legitimate output.
        let raw = r#"He said "wait…" and left!!"#;
        assert_eq!(finish_transcript(raw, true, false), raw);
    }

    #[test]
    fn does_not_leave_a_space_before_punctuation() {
        // A filler followed by a detached comma keeps the comma, attached to the word before.
        assert_eq!(
            finish_transcript("hello um , world", true, true),
            "Hello, world"
        );
        // A comma that belonged to the filler goes away with it.
        assert_eq!(
            finish_transcript("hello um, world", true, true),
            "Hello world"
        );
    }

    #[test]
    fn preserves_malayalam_unicode_and_bilingual_text() {
        assert_eq!(
            finish_transcript("  നമസ്കാരം, എങ്ങനെയുണ്ട്?  ", true, true),
            "നമസ്കാരം, എങ്ങനെയുണ്ട്?"
        );
        assert_eq!(
            finish_transcript("um ഇന്നത്തെ meeting 5 PM ആണ്", true, true),
            "ഇന്നത്തെ meeting 5 PM ആണ്"
        );
    }
}
