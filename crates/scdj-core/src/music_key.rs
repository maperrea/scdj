//! Musical keys (PLAN.md P4.1/P4.6). A track's key is stored as its Camelot code
//! (`"1A"` to `"12B"`: the letter is `A` for minor and `B` for major). Notation
//! (`Am`, `C#m`, `F major`) is accepted when a key is entered and shown as a tooltip.

/// Camelot number of each pitch class (C = 0 … B = 11) as a minor key.
const MINOR: [u8; 12] = [5, 12, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10];
/// The same as a major key.
const MAJOR: [u8; 12] = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1];

/// The usual DJ spelling of each Camelot number (index = number - 1).
const MINOR_NAMES: [&str; 12] = [
    "Abm", "Ebm", "Bbm", "Fm", "Cm", "Gm", "Dm", "Am", "Em", "Bm", "F#m", "C#m",
];
const MAJOR_NAMES: [&str; 12] = [
    "B", "F#", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E",
];

/// The Camelot code (`"8A"`) of a key typed as a Camelot code (`8A`, `8a`, `08A`) or in
/// musical notation: a root `A`-`G`, an optional `#`/`b`/`♯`/`♭`, then minor (`m`, `min`,
/// `minor`) or major (nothing, `M`, `maj`, `major`), with or without a space. Enharmonic
/// spellings give the same code (`C#m` = `Dbm` = `12A`). `None` if it isn't a key.
pub fn parse_key(input: &str) -> Option<String> {
    let input = input.trim();
    parse_camelot(input).or_else(|| parse_notation(input))
}

fn parse_camelot(input: &str) -> Option<String> {
    let letter = input.chars().last()?.to_ascii_uppercase();
    if letter != 'A' && letter != 'B' {
        return None;
    }
    let digits = &input[..input.len() - 1];
    if digits.is_empty() || digits.len() > 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: u8 = digits.parse().ok()?;
    (1..=12)
        .contains(&number)
        .then(|| format!("{number}{letter}"))
}

fn parse_notation(input: &str) -> Option<String> {
    let mut chars = input.chars();
    let root = chars.next()?.to_ascii_uppercase();
    let mut pitch: i32 = match root {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut rest = chars.as_str();
    if let Some(accidental) = rest.chars().next() {
        let shift = match accidental {
            '#' | '♯' => 1,
            'b' | '♭' => -1,
            _ => 0,
        };
        if shift != 0 {
            pitch += shift;
            rest = &rest[accidental.len_utf8()..];
        }
    }
    let pitch = pitch.rem_euclid(12) as usize;
    let rest = rest.trim();
    let minor = match rest {
        "M" | "" => false,
        _ => match rest.to_ascii_lowercase().as_str() {
            "maj" | "major" => false,
            "m" | "min" | "minor" => true,
            _ => return None,
        },
    };
    Some(if minor {
        format!("{}A", MINOR[pitch])
    } else {
        format!("{}B", MAJOR[pitch])
    })
}

/// The musical name of a Camelot code (`"8A"` → `"Am"`), in the usual DJ spelling.
pub fn musical_name(camelot: &str) -> Option<&'static str> {
    let canonical = parse_camelot(camelot)?;
    let (number, letter) = canonical.split_at(canonical.len() - 1);
    let index = number.parse::<usize>().ok()? - 1;
    Some(if letter == "A" {
        MINOR_NAMES[index]
    } else {
        MAJOR_NAMES[index]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_camelot_codes() {
        assert_eq!(parse_key("8A").as_deref(), Some("8A"));
        assert_eq!(parse_key(" 8a ").as_deref(), Some("8A"));
        assert_eq!(parse_key("08A").as_deref(), Some("8A"));
        assert_eq!(parse_key("12b").as_deref(), Some("12B"));
        assert_eq!(parse_key("1A").as_deref(), Some("1A"));
        for bad in ["", "0A", "13A", "8", "8C", "123A", "-1A", "8 A"] {
            assert_eq!(parse_key(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn parses_notation() {
        let cases = [
            ("Am", "8A"),
            ("a minor", "8A"),
            ("A min", "8A"),
            ("Amin", "8A"),
            ("A", "11B"),
            ("A major", "11B"),
            ("AM", "11B"),
            ("Amaj", "11B"),
            ("C", "8B"),
            ("Cm", "5A"),
            ("C#m", "12A"),
            ("Dbm", "12A"),
            ("C♯m", "12A"),
            ("D♭ minor", "12A"),
            ("Db", "3B"),
            ("C#", "3B"),
            ("G#m", "1A"),
            ("Abm", "1A"),
            ("Ab", "4B"),
            ("D#m", "2A"),
            ("Ebm", "2A"),
            ("A#m", "3A"),
            ("Bbm", "3A"),
            ("Bb", "6B"),
            ("bb", "6B"),
            ("B", "1B"),
            ("Bm", "10A"),
            ("F#m", "11A"),
            ("Gbm", "11A"),
            ("F#", "2B"),
            ("Gb", "2B"),
            ("E", "12B"),
            ("Em", "9A"),
            ("Fm", "4A"),
            ("F", "7B"),
            ("Gm", "6A"),
            ("G", "9B"),
            ("Dm", "7A"),
            ("D", "10B"),
            ("Eb", "5B"),
            ("Cb", "1B"),
            ("B#", "8B"),
            ("E#m", "4A"),
            ("Fbm", "9A"),
        ];
        for (input, expected) in cases {
            assert_eq!(parse_key(input).as_deref(), Some(expected), "{input:?}");
        }
        for bad in ["H", "Am7", "Axm", "C##", "major", "x"] {
            assert_eq!(parse_key(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn names_round_trip() {
        for number in 1..=12 {
            for letter in ['A', 'B'] {
                let code = format!("{number}{letter}");
                let name = musical_name(&code).unwrap();
                assert_eq!(parse_key(name).as_deref(), Some(code.as_str()), "{name}");
            }
        }
        assert_eq!(musical_name("8A"), Some("Am"));
        assert_eq!(musical_name("8B"), Some("C"));
        assert_eq!(musical_name("12A"), Some("C#m"));
        assert_eq!(musical_name("0A"), None);
    }
}
