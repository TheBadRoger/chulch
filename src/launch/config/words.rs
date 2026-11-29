use anyhow::{Result, ensure};
use serde::{Deserialize, Deserializer, Serializer};

// Double quotes use Windows backslash escaping; single quotes keep paths literal.
pub(crate) fn split(input: &str) -> Result<Vec<String>> {
    let mut args = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut started = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' && quote != Some('\'') {
            let mut count = 1;
            while chars.next_if_eq(&'\\').is_some() {
                count += 1;
            }
            if chars.peek() == Some(&'"') {
                word.extend(std::iter::repeat_n('\\', count / 2));
                if count % 2 == 1 {
                    chars.next();
                    word.push('"');
                }
            } else {
                word.extend(std::iter::repeat_n('\\', count));
            }
            started = true;
            continue;
        }
        if let Some(delimiter) = quote {
            if ch != delimiter || chars.next_if_eq(&delimiter).is_some() {
                word.push(ch);
            } else {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            started = true;
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if started {
                args.push(std::mem::take(&mut word));
                started = false;
            }
        } else {
            started = true;
            word.push(ch);
        }
    }
    ensure!(quote.is_none(), "Unclosed quote in argument string");
    if started {
        args.push(word);
    }
    Ok(args)
}

pub(crate) fn join(words: &[String]) -> String {
    words
        .iter()
        .map(|word| {
            if word.is_empty()
                || word
                    .chars()
                    .any(|ch| ch.is_whitespace() || ch == '"' || ch == '\'')
            {
                format!("'{}'", word.replace('\'', "''"))
            } else {
                word.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn serialize<S: Serializer>(words: &[String], s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&join(words))
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Input {
        Text(String),
        Legacy(Vec<String>),
    }
    match Input::deserialize(d)? {
        Input::Text(s) => split(&s).map_err(serde::de::Error::custom),
        Input::Legacy(words) => Ok(words),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_quotes_and_empty_arguments_survive() {
        let words =
            split(r#"--label "two words" -Dhome='C:\my dir\' "" 'it''s' \\server\share $X ;"#)
                .unwrap();
        assert_eq!(
            words,
            [
                "--label",
                "two words",
                r"-Dhome=C:\my dir\",
                "",
                "it's",
                r"\\server\share",
                "$X",
                ";"
            ]
        );
        assert_eq!(split(&join(&words)).unwrap(), words);
        assert_eq!(
            split(r#"--label "say \"hello\"" "C:\my dir\\""#).unwrap(),
            ["--label", "say \"hello\"", r"C:\my dir\"]
        );
        assert!(split("one 'two").is_err());
    }
}
