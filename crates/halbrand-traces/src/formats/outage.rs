//! Runs that an error of the machine or of the model's service ended in the middle.

use crate::trace::TraceError;

/// What the names of such errors hold, in any harness. A limit that the agent reached, a full
/// context window and a loop that it was stuck in are not here, because they are its own doing.
const OUTAGES: [&str; 22] = [
    "APIError",
    "APITimeoutError",
    "AgentRuntime",
    "AuthenticationError",
    "BadGatewayError",
    "BudgetExceededError",
    "ConnectionError",
    "InternalServerError",
    "KeyboardInterrupt",
    "LLMTimeoutError",
    "PermissionDeniedError",
    "RateLimitError",
    "RetryError",
    "STATUS$ERROR_LLM_AUTHENTICATION",
    "STATUS$ERROR_LLM_INTERNAL_SERVER_ERROR",
    "STATUS$ERROR_LLM_OUT_OF_CREDITS",
    "STATUS$ERROR_LLM_SERVICE_UNAVAILABLE",
    "ServiceUnavailableError",
    "exit_api",
    "exit_environment_error",
    "exit_error",
    "litellm.Timeout",
];

/// Refuses a run that such an error ended. `ending` is what the harness says about its end.
pub(super) fn refuse_outage(ending: Option<&str>) -> Result<(), TraceError> {
    let ending = ending.unwrap_or_default();
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$');
    let is_outage = |word: &&str| {
        // Some harnesses write only the last part of `litellm.Timeout`.
        ending == "Timeout" || OUTAGES.iter().any(|name| word.contains(name))
    };
    match ending.split(|c| !is_name(c)).find(is_outage) {
        Some(outage) => Err(TraceError::CutShort {
            reason: Some(outage.to_owned()),
        }),
        None => Ok(()),
    }
}
