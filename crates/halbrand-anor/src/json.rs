//! Reading the JSON in which Python and the browser hand over their arguments.

use serde::de::DeserializeOwned;
use serde_path_to_error::{Path, Segment};

use crate::error::{AnorError, AnorResult};
use crate::schema::shown_field;
use crate::text::shortened;

/// Reads one argument. An error names the part of it that is wrong, such as
/// `trials[3].observations[0]`. It does not repeat text that it found there, which could be
/// private.
pub fn read_json<T: DeserializeOwned>(argument: &str, json: &str) -> AnorResult<T> {
    let mut json = serde_json::Deserializer::from_str(json);
    let value = serde_path_to_error::deserialize(&mut json)
        .map_err(|error| bad_argument(place(argument, error.path()), error.inner()))?;
    // Without this, whatever follows the value would be ignored.
    json.end()
        .map_err(|error| bad_argument(argument.to_owned(), &error))?;
    Ok(value)
}

/// Reads a file that someone else may have written. The error says where it is wrong, but never
/// repeats what is there, which can be private.
pub fn read_stored_json<T: DeserializeOwned>(json: &str) -> AnorResult<T> {
    // Keeping track of the place takes time, so only a file with a mistake is read that way.
    if let Ok(value) = serde_json::from_str(json) {
        return Ok(value);
    }
    let mut json = serde_json::Deserializer::from_str(json);
    let value = serde_path_to_error::deserialize(&mut json).map_err(|error| {
        let place = place("", error.path());
        let place = shortened(place.trim_start_matches('.'), LONGEST_PLACE);
        let (line, problem) = (error.inner().line(), stored_json_problem(error.inner()));
        AnorError::Json(match place.as_str() {
            "" => format!("line {line}: {problem}"),
            place => format!("line {line}, at {place}: {problem}"),
        })
    })?;
    json.end().map_err(|error| {
        let line = error.line();
        AnorError::Json(format!("line {line}: there is text after the end"))
    })?;
    Ok(value)
}

/// The most characters of a place in a file that an error shows.
const LONGEST_PLACE: usize = 120;

/// What is wrong with a value in a stored file, without repeating it.
#[must_use]
pub fn stored_json_problem(error: &serde_json::Error) -> String {
    let text = error.to_string();
    // The names of missing fields come from Halbrand, not from the file.
    let missing = text.strip_prefix("missing field `");
    match missing.and_then(|rest| rest.split_once('`')) {
        Some((field, _)) => format!("the field '{field}' is missing"),
        None if error.is_data() => "this is not what Halbrand stores there".to_owned(),
        None => "this is not valid JSON".to_owned(),
    }
}

fn place(argument: &str, path: &Path) -> String {
    let inside = |place, segment: &Segment| match segment {
        Segment::Seq { index } => format!("{place}[{index}]"),
        Segment::Map { key: name } | Segment::Enum { variant: name } => {
            format!("{place}.{}", shown_field(name))
        }
        Segment::Unknown => place,
    };
    path.iter().fold(argument.to_owned(), inside)
}

fn bad_argument(place: String, error: &serde_json::Error) -> AnorError {
    // The position in the JSON says nothing to someone who never saw it.
    let problem = error.to_string();
    let problem = problem
        .rsplit_once(" at line ")
        .map_or(problem.as_str(), |(problem, _)| problem);
    AnorError::BadArgument {
        place,
        problem: without_text(problem),
    }
}

/// Takes the text that was found out of a message, unless it is the name of a field.
fn without_text(problem: &str) -> String {
    for (kind, start, end) in [
        ("invalid type: string", " \"", "\", expected "),
        ("invalid value: string", " \"", "\", expected "),
        ("unknown variant", " `", "`, expected "),
        ("unknown field", " `", "`, expected "),
    ] {
        let quoted = problem.strip_prefix(kind);
        let quoted = quoted.and_then(|rest| rest.strip_prefix(start));
        let Some((found, expected)) = quoted.and_then(|rest| rest.rsplit_once(end)) else {
            continue;
        };
        if kind == "unknown field" && shown_field(found) == found {
            break;
        }
        return format!("{kind}, expected {expected}");
    }
    problem.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(json: &str) -> String {
        read_json::<Vec<std::collections::BTreeMap<String, Vec<u8>>>>("trials", json)
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn an_error_about_a_stored_file_never_repeats_what_is_there() {
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Stored {
            #[allow(dead_code)]
            names: std::collections::BTreeMap<String, Vec<u8>>,
        }
        let problem = |json: &str| read_stored_json::<Stored>(json).unwrap_err().to_string();
        let wrong = "this is not what Halbrand stores there";
        assert_eq!(
            problem("{\"names\": {\n\"a\": [1, \"secret\"]}}"),
            format!("line 2, at names.a[1]: {wrong}")
        );
        assert_eq!(problem("[\"secret\"]"), format!("line 1, at [0]: {wrong}"));
        assert_eq!(problem("{}"), "line 1: the field 'names' is missing");
        assert_eq!(
            problem("{\"names\": {\"secret"),
            "line 1, at names: this is not valid JSON"
        );
        assert_eq!(
            problem("{\"names\": {}} secret"),
            "line 1: there is text after the end"
        );
        // A file can hold any text as a name, and the name of a model or a file helps to find it.
        assert_eq!(
            problem("{\"names\": {\"\\u001b[2J a secret\": 1}}"),
            format!("line 1, at names.a field with an odd name: {wrong}")
        );
        assert_eq!(
            problem("{\"names\": {\"model/tree.json\": 1}}"),
            format!("line 1, at names.model/tree.json: {wrong}")
        );
        assert!(read_stored_json::<Stored>("{\"names\": {\"a\": [1]}}\n").is_ok());
    }

    #[test]
    fn an_error_names_the_part_that_is_wrong() {
        let wrong_number = "invalid value: integer `300`, expected u8";
        assert_eq!(
            problem(r#"[{"seen": [1]}, {"seen": [1, 300]}]"#),
            format!("trials[1].seen[1]: {wrong_number}")
        );
        assert_eq!(
            problem("5"),
            "trials: invalid type: integer `5`, expected a sequence"
        );
        assert_eq!(problem("[{"), "trials[0]: EOF while parsing an object");
        let error =
            read_json::<std::collections::BTreeMap<String, u8>>("limits", "{\"most\": 300}");
        assert_eq!(
            error.unwrap_err().to_string(),
            format!("limits.most: {wrong_number}")
        );
    }

    #[test]
    fn an_error_does_not_repeat_the_text_that_was_found() {
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct Event {
            seq: u64,
            mode: crate::InputMode,
        }
        let problem = |json: &str| {
            let error = read_json::<Vec<Event>>("records", json).unwrap_err();
            error.to_string()
        };
        // The second one looks like the end of the message.
        for text in ["my secret", "a\\\", expected `, expected z"] {
            assert_eq!(
                problem(&format!(r#"[{{"seq": "{text}"}}]"#)),
                "records[0].seq: invalid type: string, expected u64"
            );
            let modes = problem(&format!(r#"[{{"mode": "{text}"}}]"#));
            let expected = "records[0].mode: unknown variant, expected one of `mouse_keyboard`, ";
            assert!(modes.starts_with(expected), "{modes}");
            assert_eq!(
                problem(&format!(r#"[{{"{text}": 1}}]"#)),
                "records[0].a field with an odd name: unknown field, expected `seq` or `mode`"
            );
        }
        // A misspelled name is worth showing.
        assert_eq!(
            problem(r#"[{"sec": 1}]"#),
            "records[0].sec: unknown field `sec`, expected `seq` or `mode`"
        );
    }

    #[test]
    fn nothing_may_follow_the_value() {
        for more in ["[]", "x", ", {}"] {
            assert_eq!(
                problem(&format!("[] {more}")),
                "trials: trailing characters"
            );
        }
        assert!(read_json::<Vec<u8>>("trials", " [1] \n").is_ok());
    }
}
