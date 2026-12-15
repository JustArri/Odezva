pub struct EvaluationError;

impl From<String> for EvaluationError {
    fn from(_value: String) -> Self {
        Self
    }
}
