//! Error messages for `Parser::error_` in the words of upstream, for programs
//! that look for them.

use flatc_rs_compiler::{AnalyzeError, CompilerError};

pub fn compiler_message(error: &CompilerError) -> String {
    match error {
        // The path is a made-up one if the source has none.
        CompilerError::ParseError { message, .. } => message.clone(),
        CompilerError::AnalyzeError(AnalyzeError::Invalid { message, span }) => match span {
            Some(span) => format!("{}: {}: error: {message}", span.line, span.col),
            None => format!("error: {message}"),
        },
        CompilerError::AnalyzeError(error) => error.to_string(),
        CompilerError::IncludeNotFound { include, .. } => {
            format!("unable to locate include file: {include}")
        }
        error => error.to_string(),
    }
}
