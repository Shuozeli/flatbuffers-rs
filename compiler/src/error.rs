use crate::schema::Span;

#[derive(Debug, thiserror::Error)]
pub enum AnalyzeError {
    /// What is wrong, in the words of upstream.
    #[error("{}{message}", format_position(.span.as_ref()))]
    Invalid { message: String, span: Option<Span> },

    #[error("circular struct dependency: {}", format_cycle(.0))]
    CircularStruct(Vec<String>),

    #[error("struct nesting depth limit exceeded ({depth} levels) while computing layout for '{type_name}'")]
    StructDepthLimitExceeded { depth: usize, type_name: String },

    #[error(
        "invalid type index {index} in struct '{struct_name}': out of range (max {max_index})"
    )]
    InvalidTypeIndex {
        struct_name: String,
        index: i32,
        max_index: usize,
    },

    #[error("Leaking private implementation, verify all objects have similar annotations")]
    PrivateLeak {
        public_type: String,
        private_type: String,
    },

    #[error("schema size limit exceeded: {detail}")]
    SchemaSizeLimitExceeded { detail: String },

    #[error("internal error: {0}")]
    InternalError(String),
}

fn format_cycle(names: &[String]) -> String {
    names.join(" -> ")
}

fn format_position(span: Option<&Span>) -> String {
    span.map_or_else(String::new, |span| {
        let file = span.file.as_deref().unwrap_or("<input>");
        format!("{file}:{}:{}: ", span.line, span.col)
    })
}

pub type Result<T> = std::result::Result<T, AnalyzeError>;
