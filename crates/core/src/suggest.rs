//! Search engine autocomplete suggestions: known endpoints, gating rules, and OpenSearch JSON
//! parsing. Pure logic, no network.

use crate::url::{self, Typed};

/// Maximum number of suggestion rows shown below the search row.
pub const MAX_SUGGESTIONS: usize = 5;

/// Default suggest URL template for a known search engine, chosen from its `[search] url` host.
/// Returns `None` for unknown engines so the app never guesses an endpoint.
pub fn known_url(search_url: &str) -> Option<&'static str> {
    let host = url::host(search_url)?.to_ascii_lowercase();
    if host == "duckduckgo.com" || host.ends_with(".duckduckgo.com") {
        Some("https://duckduckgo.com/ac/?q={}&type=list")
    } else if host == "kagi.com" || host.ends_with(".kagi.com") {
        Some("https://kagi.com/api/autosuggest?q={}")
    } else if is_google_host(&host) {
        Some("https://suggestqueries.google.com/complete/search?client=firefox&q={}")
    } else {
        None
    }
}

/// Known Google search domain TLDs (single-label ccTLDs and two-label ccSLDs).
const GOOGLE_TLDS: &[&str] = &[
    "com", "ad", "ae", "al", "am", "as", "at", "az", "ba", "be", "bf", "bg", "bi", "bj", "bs", "bt",
    "by", "ca", "cat", "cd", "cf", "cg", "ch", "ci", "cl", "cm", "cn", "cv", "cz", "de", "dj", "dk",
    "dm", "dz", "ee", "es", "fi", "fm", "fr", "ga", "ge", "gg", "gl", "gm", "gr", "gy", "hn", "hr",
    "ht", "hu", "ie", "im", "iq", "is", "it", "je", "jo", "kg", "ki", "kz", "la", "li", "lk", "lt",
    "lu", "lv", "md", "me", "mg", "mk", "ml", "mn", "ms", "mu", "mv", "mw", "ne", "nl", "no", "nr",
    "nu", "pl", "pn", "ps", "pt", "ro", "rs", "ru", "rw", "sc", "se", "sh", "si", "sk", "sm", "sn",
    "so", "sr", "st", "td", "tg", "tl", "tm", "tn", "to", "tt", "vg", "vu", "ws",
    "co.ao", "co.bw", "co.ck", "co.cr", "co.id", "co.il", "co.in", "co.jp", "co.ke", "co.kr",
    "co.ls", "co.ma", "co.mz", "co.nz", "co.th", "co.tz", "co.ug", "co.uk", "co.uz", "co.ve",
    "co.vi", "co.za", "co.zm", "co.zw",
    "com.af", "com.ag", "com.ai", "com.ar", "com.au", "com.bd", "com.bh", "com.bn", "com.bo",
    "com.br", "com.bz", "com.co", "com.cu", "com.cy", "com.do", "com.ec", "com.eg", "com.et",
    "com.fj", "com.gh", "com.gi", "com.gt", "com.hk", "com.jm", "com.kh", "com.kw", "com.lb",
    "com.ly", "com.mm", "com.mt", "com.mx", "com.my", "com.na", "com.ng", "com.ni", "com.np",
    "com.om", "com.pa", "com.pe", "com.pg", "com.ph", "com.pk", "com.pr", "com.py", "com.qa",
    "com.sa", "com.sb", "com.sg", "com.sl", "com.sv", "com.tj", "com.tr", "com.tw", "com.ua",
    "com.uy", "com.vc", "com.vn",
];

fn is_google_host(host: &str) -> bool {
    let base = host.strip_prefix("www.").unwrap_or(host);
    // google.com, google.fr, google.co.uk, encrypted.google.com, etc.
    base == "google.com"
        || base.ends_with(".google.com")
        || base.strip_prefix("google.").is_some_and(|tld| GOOGLE_TLDS.contains(&tld))
}

/// Decides whether `query` should fetch search suggestions, returning `(request_url, trimmed_query)`.
///
/// Only fires when:
/// - not in private browsing (never sends anything typed in a private space);
/// - suggestions are enabled and have a URL template;
/// - `query` reads as a search (`Typed::Search`), never empty and never an address (`Typed::Url`).
pub fn request(query: &str, private: bool, suggest_template: Option<&str>) -> Option<(String, String)> {
    if private {
        return None;
    }
    let template = suggest_template?.trim();
    if template.is_empty() {
        return None;
    }
    let trimmed = query.trim();
    if trimmed.starts_with('/') || trimmed.starts_with('~') {
        return None;
    }
    match url::interpret(query)? {
        Typed::Search(words) => Some((url::search_url(template, &words), words)),
        Typed::Url(_) => None,
    }
}

/// Parses an OpenSearch-suggestions JSON response (`[query, [suggestions...], ...]`), as returned
/// by DuckDuckGo (`?q={}&type=list`), Google (`?client=firefox&q={}`), and Kagi
/// (`/api/autosuggest?q={}`).
///
/// Drops blanks, exact case-insensitive repeats of `query`, and case-insensitive duplicates,
/// preserving server order up to `limit`. Malformed input yields an empty list.
pub fn parse_opensearch(body: &str, query: &str, limit: usize) -> Vec<String> {
    if limit == 0 {
        return vec![];
    }
    let Ok(serde_json::Value::Array(root)) = serde_json::from_str::<serde_json::Value>(body) else {
        return vec![];
    };
    let Some(serde_json::Value::Array(raw)) = root.get(1) else {
        return vec![];
    };
    let ql = query.trim().to_lowercase();
    let mut seen: Vec<String> = Vec::with_capacity(limit);
    let mut out: Vec<String> = Vec::with_capacity(limit);
    for item in raw {
        let Some(s) = item.as_str() else { continue };
        let s = s.trim();
        if s.is_empty() {
            continue;
        }
        let lower = s.to_lowercase();
        if lower == ql || seen.iter().any(|p| p == &lower) {
            continue;
        }
        seen.push(lower);
        out.push(s.to_string());
        if out.len() >= limit {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_engines_resolve_and_unknown_ones_return_none() {
        assert_eq!(known_url("https://duckduckgo.com/?q={}"), Some("https://duckduckgo.com/ac/?q={}&type=list"));
        assert_eq!(known_url("https://html.duckduckgo.com/html/?q={}"), Some("https://duckduckgo.com/ac/?q={}&type=list"));
        assert_eq!(known_url("https://www.google.com/search?q={}"), Some("https://suggestqueries.google.com/complete/search?client=firefox&q={}"));
        assert_eq!(known_url("https://google.fr/search?q={}"), Some("https://suggestqueries.google.com/complete/search?client=firefox&q={}"));
        assert_eq!(known_url("https://google.co.uk/search?q={}"), Some("https://suggestqueries.google.com/complete/search?client=firefox&q={}"));
        assert_eq!(known_url("https://kagi.com/search?q={}"), Some("https://kagi.com/api/autosuggest?q={}"));
        assert_eq!(known_url("https://searx.example.org/search?q={}"), None);
        assert_eq!(known_url("https://notgoogle.com/?q={}"), None);
        assert_eq!(known_url("https://google.evil.com/?q={}"), None);
        assert_eq!(known_url("https://google.localhost/?q={}"), None);
        assert_eq!(known_url("https://www.google.evil.com/?q={}"), None);
        assert_eq!(known_url("not a url"), None);
    }

    #[test]
    fn parses_real_ddg_google_and_kagi_shapes() {
        // Real response from https://duckduckgo.com/ac/?q=rust+async&type=list
        let ddg = r#"["rust async",["rust async","rust async trait","rust async await","rust async runtime","rust async stream","rust async book","rust async fn","rust async-std"]]"#;
        assert_eq!(
            parse_opensearch(ddg, "rust async", 5),
            vec!["rust async trait", "rust async await", "rust async runtime", "rust async stream", "rust async book"]
        );

        // Real response from https://suggestqueries.google.com/complete/search?client=firefox&q=rust+async
        let google = r#"["rust async",["rust async","rust async trait","rust async await","rust async book"],[],{"google:suggestsubtypes":[[512],[512],[512],[512]]}]"#;
        assert_eq!(parse_opensearch(google, "Rust Async", 5), vec!["rust async trait", "rust async await", "rust async book"]);

        // Real response from https://kagi.com/api/autosuggest?q=rust+async
        let kagi = r#"["rust async",["rust async drop","rust async closures","rust asynciterator","async await rust"]]"#;
        assert_eq!(parse_opensearch(kagi, "rust async", 5), vec!["rust async drop", "rust async closures", "rust asynciterator", "async await rust"]);
    }

    #[test]
    fn parser_dedups_and_handles_bad_shapes() {
        let dup = r#"["q",["", "  ", "Q", "alpha", "Alpha", 42, null, "beta"]]"#;
        assert_eq!(parse_opensearch(dup, "q", 5), vec!["alpha", "beta"]);
        assert!(parse_opensearch("not json", "q", 5).is_empty());
        assert!(parse_opensearch("{}", "q", 5).is_empty());
        assert!(parse_opensearch(r#"["q"]"#, "q", 5).is_empty());
        assert!(parse_opensearch(r#"["q", "not-an-array"]"#, "q", 5).is_empty());
        assert!(parse_opensearch(r#"["q", ["a"]]"#, "q", 0).is_empty());
    }

    #[test]
    fn request_gates_on_search_privacy_and_template() {
        let tpl = Some("https://duckduckgo.com/ac/?q={}&type=list");
        assert_eq!(request("rust async", false, tpl), Some(("https://duckduckgo.com/ac/?q=rust+async&type=list".into(), "rust async".into())));
        assert_eq!(request("  rust  ", false, tpl), Some(("https://duckduckgo.com/ac/?q=rust&type=list".into(), "rust".into())));
        // Never in private browsing.
        assert_eq!(request("rust async", true, tpl), None);
        // Never for addresses or empty input.
        assert_eq!(request("", false, tpl), None);
        assert_eq!(request("   ", false, tpl), None);
        assert_eq!(request("github.com", false, tpl), None);
        assert_eq!(request("https://example.com", false, tpl), None);
        assert_eq!(request("localhost:3000", false, tpl), None);
        assert_eq!(request("chrome://settings", false, tpl), None);
        // Never leak local paths (including partial paths with spaces) to search engines.
        assert_eq!(request("/Users/me/My Folder", false, tpl), None);
        assert_eq!(request("~/Documents/Taxes 2025", false, tpl), None);
        // Never when off or empty template.
        assert_eq!(request("rust async", false, None), None);
        assert_eq!(request("rust async", false, Some("")), None);
    }
}
