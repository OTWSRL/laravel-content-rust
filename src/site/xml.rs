//! Words in XML, for the feed and the sitemap.

/// `text` as the content of an element or of an attribute. What XML has no place for, a control character say, is left out:
/// with one in it no reader takes any of the file.
pub(crate) fn escaped(text: &str) -> String {
    let mut written = String::with_capacity(text.len());
    for letter in text.chars().filter(|letter| is_a_character(*letter)) {
        match letter {
            '&' => written.push_str("&amp;"),
            '<' => written.push_str("&lt;"),
            '>' => written.push_str("&gt;"),
            '"' => written.push_str("&quot;"),
            letter => written.push(letter),
        }
    }

    written
}

/// `html` in a section that is read as it stands.
pub(crate) fn as_it_stands(html: &str) -> String {
    let html: String = html.chars().filter(|letter| is_a_character(*letter)).collect();

    // The end of such a section can't stand in one: it is divided among two.
    format!("<![CDATA[{}]]>", html.replace("]]>", "]]]]><![CDATA[>"))
}

const fn is_a_character(letter: char) -> bool {
    matches!(letter, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_text_ends_what_it_stands_in_and_none_has_a_character_that_xml_has_not() {
        assert_eq!(
            escaped("a < b & \"c\"\u{8}\u{b}\u{fffe}\n"),
            "a &lt; b &amp; &quot;c&quot;\n"
        );
        assert_eq!(
            as_it_stands("<p>a]]>b\u{1f}</p>"),
            "<![CDATA[<p>a]]]]><![CDATA[>b</p>]]>"
        );
        assert_eq!(as_it_stands("]]]>"), "<![CDATA[]]]]]><![CDATA[>]]>");
    }
}
