//! Reading the JSON in which Python and the browser hand over their arguments.

use serde::de::DeserializeOwned;

use crate::error::{AnorError, AnorResult};

/// Reads one argument. An error names the part of it that is wrong, such as
/// `trials[3].observations[0]`.
pub fn read_json<T: DeserializeOwned>(argument: &str, json: &str) -> AnorResult<T> {
    let mut json = serde_json::Deserializer::from_str(json);
    let value = serde_path_to_error::deserialize(&mut json).map_err(|error| {
        // It writes a question mark where the text ends too early.
        let inside = error.path().to_string();
        let place = match inside.trim_end_matches(['?', '.']) {
            "" => argument.to_owned(),
            inside if inside.starts_with('[') => format!("{argument}{inside}"),
            inside => format!("{argument}.{inside}"),
        };
        bad_argument(place, error.inner())
    })?;
    // Without this, whatever follows the value would be ignored.
    json.end()
        .map_err(|error| bad_argument(argument.to_owned(), &error))?;
    Ok(value)
}

fn bad_argument(place: String, error: &serde_json::Error) -> AnorError {
    // The position in the JSON says nothing to someone who never saw it.
    let problem = error.to_string();
    let problem = problem
        .rsplit_once(" at line ")
        .map_or(problem.as_str(), |(problem, _)| problem);
    AnorError::BadArgument {
        place,
        problem: problem.to_owned(),
    }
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
