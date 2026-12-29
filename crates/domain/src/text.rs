//! Cleaning what people type. Each function returns the code of the problem.

pub type Clean = Result<String, &'static str>;

pub fn name(value: &str) -> Clean {
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let valid = (1..=120).contains(&value.chars().count()) && !value.chars().any(char::is_control);
    if valid { Ok(value) } else { Err("invalid_name") }
}

pub fn email(value: &str) -> Clean {
    let value = value.trim().to_lowercase();
    let valid = value.len() <= 254
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
        && value.split_once('@').is_some_and(|(user, host)| {
            !user.is_empty()
                && !host.contains('@')
                && host.split('.').count() > 1
                && host.split('.').all(|p| !p.is_empty())
        });
    if valid { Ok(value) } else { Err("invalid_email") }
}

/// Codes are typed, printed and scanned, so they stay short and simple.
pub fn code(value: &str) -> Clean {
    let value = value.trim().to_uppercase();
    let valid = (1..=20).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if valid { Ok(value) } else { Err("invalid_code_format") }
}

/// Without accents or capitals, because nobody writes them when searching.
pub fn plain(text: &str) -> String {
    let letter = |c| match c {
        'á' | 'â' | 'ã' | 'à' | 'ä' | 'å' | 'ā' | 'ă' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'é' | 'ê' | 'è' | 'ë' | 'ē' => 'e',
        'í' | 'î' | 'ì' | 'ï' | 'ī' | 'ı' => 'i',
        'ñ' => 'n',
        'ó' | 'ô' | 'õ' | 'ò' | 'ö' | 'ø' | 'ō' => 'o',
        'ş' | 'š' => 's',
        'ú' | 'û' | 'ù' | 'ü' | 'ū' => 'u',
        c => c,
    };
    text.trim().to_lowercase().chars().map(letter).collect()
}

/// Why a record is corrected.
pub fn reason(value: &str) -> Clean {
    let value = value.trim();
    if (3..=300).contains(&value.chars().count()) { Ok(value.to_owned()) } else { Err("invalid_reason") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_lose_extra_spaces() {
        assert_eq!(name("  Ana   López "), Ok("Ana López".into()));
        assert!(name(" ").is_err() && name(&"x".repeat(121)).is_err() && name("a\0b").is_err());
    }

    #[test]
    fn emails_are_lowercase_and_have_a_domain() {
        assert_eq!(email(" Ana@Example.MX "), Ok("ana@example.mx".into()));
        for bad in ["", "ana", "@x.mx", "ana@", "ana@x", "ana@x..mx", "a b@x.mx", "a@b@x.mx"] {
            assert!(email(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn codes_are_uppercase_ascii() {
        assert_eq!(code(" n-01 "), Ok("N-01".into()));
        for bad in ["", "Ñ1", "A 1", "A_1", &"A".repeat(21)] {
            assert!(code(bad).is_err(), "{bad}");
        }
    }
}
