use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct ParsedChannelList {
    pub logins: Vec<String>,
    pub skipped: usize,
}

/// Cleans and normalizes a raw multiline channel list (`.txt` file or pasted text).
/// Handles whitespace, empty lines, leading `@`, Twitch URLs (`https://www.twitch.tv/<login>`),
/// lowercasing, Twitch username format validation, and deduplication.
pub fn parse_channel_list_text(raw: &str) -> ParsedChannelList {
    let mut seen: HashSet<String> = HashSet::new();
    let mut logins: Vec<String> = Vec::new();
    let mut skipped: usize = 0;

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }

        // Allow comma/semicolon-separated entries on a single line as well as 1-per-line
        for piece in trimmed.split([',', ';']) {
            let item = piece.trim();
            if item.is_empty() {
                continue;
            }
            match extract_clean_login(item) {
                Some(login) => {
                    if seen.insert(login.clone()) {
                        logins.push(login);
                    }
                }
                None => {
                    skipped += 1;
                }
            }
        }
    }

    ParsedChannelList { logins, skipped }
}

/// Extracts and validates a single Twitch login from a raw username, `@username`, or Twitch URL.
pub fn extract_clean_login(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    if s.is_empty() {
        return None;
    }

    // Strip wrapping quotes if present
    s = s.trim_matches(|c| c == '"' || c == '\'').trim();

    // Handle full or partial Twitch URLs
    let lower = s.to_lowercase();
    let candidate = if let Some(idx) = lower.find("twitch.tv/") {
        let after = &s[idx + "twitch.tv/".len()..];
        after
            .split(['/', '?', '#', ' '])
            .next()
            .unwrap_or_default()
            .trim()
    } else {
        s.trim_start_matches('@').trim()
    };

    let clean = candidate.trim_start_matches('@').to_lowercase();
    if !is_valid_twitch_login(&clean) {
        return None;
    }

    // Reject reserved Twitch URL path segments
    if matches!(
        clean.as_str(),
        "directory"
            | "videos"
            | "downloads"
            | "settings"
            | "subscriptions"
            | "inventory"
            | "drops"
            | "wallet"
            | "search"
            | "login"
            | "signup"
            | "popout"
            | "moderator"
    ) {
        return None;
    }

    Some(clean)
}

pub fn is_valid_twitch_login(login: &str) -> bool {
    let len = login.len();
    if !(3..=25).contains(&len) {
        return false;
    }
    login
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Infers a clean default tag name from an imported filename (e.g. `C:\lists\SOT.txt` or `/lists/SOT.txt` -> `SOT`).
pub fn infer_tag_from_filename(path_or_name: &str) -> String {
    let base = path_or_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path_or_name);
    let stem = Path::new(base)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .trim();
    stem.chars().take(32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_urls_at_signs_duplicates_and_invalid_entries() {
        let raw = r#"
            # Comment line
            @StreamerOne
            https://www.twitch.tv/StreamerTwo?referrer=raid
            twitch.tv/streamer_three/about
            STREAMERONE
            invalid user!
            ab
            https://www.twitch.tv/directory/game/Sea%20of%20Thieves
            pirate42, pirate43
        "#;
        let parsed = parse_channel_list_text(raw);
        assert_eq!(
            parsed.logins,
            vec![
                "streamerone",
                "streamertwo",
                "streamer_three",
                "pirate42",
                "pirate43"
            ]
        );
        // "invalid user!", "ab", and "directory" are rejected
        assert_eq!(parsed.skipped, 3);
    }

    #[test]
    fn infers_tag_from_txt_filename() {
        assert_eq!(infer_tag_from_filename(r"C:\Users\me\Desktop\SOT.txt"), "SOT");
        assert_eq!(infer_tag_from_filename("/home/me/lists/SOT.txt"), "SOT");
        assert_eq!(infer_tag_from_filename("sea_of_thieves.txt"), "sea_of_thieves");
    }
}
