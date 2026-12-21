//! The grey completion drawn after the typed text in the search field (issue #52).
//!
//! It only shows what Enter would open: it is never part of the query, so it starts no
//! search and leaves the IME alone. → takes it, which puts the selected item's name in the
//! search field.

/// The grey text to draw right after `query` for the selected item: the rest of `title` when
/// it starts with `query` (case ignored), else the whole title after a dash, or after `=` for
/// an answer (calculator, currency). None when there is nothing to add.
pub fn ghost(query: &str, title: &str, answer: bool) -> Option<String> {
    if query.is_empty() || title.is_empty() {
        return None;
    }
    if !answer && let Some(rest) = rest_after_prefix(query, title) {
        return (!rest.is_empty()).then(|| rest.to_string());
    }
    let gap = if query.ends_with(char::is_whitespace) { "" } else { " " };
    let sign = if answer { '=' } else { '—' };
    Some(format!("{gap}{sign} {title}"))
}

/// What follows `query` in `title` when `title` starts with it, letter case ignored.
fn rest_after_prefix<'a>(query: &str, title: &'a str) -> Option<&'a str> {
    let mut chars = title.char_indices();
    for q in query.chars() {
        let (_, c) = chars.next()?;
        if !c.to_lowercase().eq(q.to_lowercase()) {
            return None;
        }
    }
    Some(chars.next().map_or("", |(i, _)| &title[i..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_the_rest_of_a_name_that_starts_with_the_query() {
        assert_eq!(ghost("chr", "Chrome", false).as_deref(), Some("ome"));
        assert_eq!(ghost("CHR", "Chrome", false).as_deref(), Some("ome"));
        assert_eq!(ghost("google ", "Google Chrome", false).as_deref(), Some("Chrome"));
        assert_eq!(ghost("微", "微信", false).as_deref(), Some("信"));
    }

    #[test]
    fn nothing_to_add_when_the_query_is_the_whole_name() {
        assert_eq!(ghost("chrome", "Chrome", false), None);
    }

    #[test]
    fn other_matches_show_the_name_after_a_dash() {
        assert_eq!(ghost("wx", "微信", false).as_deref(), Some(" — 微信"));
        assert_eq!(ghost("chrome x", "Chrome", false).as_deref(), Some(" — Chrome"));
        assert_eq!(ghost("note ", "OneNote", false).as_deref(), Some("— OneNote"));
    }

    #[test]
    fn answers_show_after_an_equals_sign() {
        assert_eq!(ghost("12*3", "36", true).as_deref(), Some(" = 36"));
        // Even when the answer happens to start with the query.
        assert_eq!(ghost("3", "3", true).as_deref(), Some(" = 3"));
        assert_eq!(ghost("1+2", "1+23", true).as_deref(), Some(" = 1+23"));
    }

    #[test]
    fn nothing_without_a_query_or_a_title() {
        assert_eq!(ghost("", "Chrome", false), None);
        assert_eq!(ghost("chr", "", false), None);
    }

    #[test]
    fn letters_that_change_length_in_lower_case_do_not_panic() {
        // 'İ' lowers to two chars; it must simply not match 'i'.
        assert_eq!(ghost("i", "İstanbul", false).as_deref(), Some(" — İstanbul"));
    }
}
