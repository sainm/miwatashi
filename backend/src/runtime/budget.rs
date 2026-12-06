use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tokio::time::Instant;

pub(crate) const MAX_TIMEOUT_SECONDS: u64 = 3600;
pub(crate) const MAX_MODEL_TURNS: u64 = 3;

pub(super) struct RunBudget {
    pub deadline: Instant,
    pub timeout: Duration,
    pub turn_limit: u64,
    used: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BudgetTrace {
    phase: &'static str,
    reason: &'static str,
    timeout_seconds: u64,
    max_model_turns: u64,
    attempted_model_turns: u64,
    task_labels: Vec<String>,
}

impl RunBudget {
    pub fn new(operator_timeout: Duration, configured: Option<&Value>) -> Self {
        let timeout = operator_timeout.min(Duration::from_secs(configured
            .and_then(|budget| budget["timeoutSeconds"].as_u64())
            .filter(|value| (1..=MAX_TIMEOUT_SECONDS).contains(value))
            .unwrap_or(MAX_TIMEOUT_SECONDS)));
        let turn_limit = configured.and_then(|budget| budget["maxModelTurns"].as_u64())
            .filter(|value| (1..=MAX_MODEL_TURNS).contains(value)).unwrap_or(MAX_MODEL_TURNS);
        Self { deadline: Instant::now() + timeout, timeout, turn_limit, used: 0 }
    }

    pub fn remaining(&self) -> u64 { self.turn_limit - self.used }

    // Count the attempt (even if a response is malformed or times out).
    pub fn claim_turn(&mut self) -> bool {
        if self.remaining() == 0 || Instant::now() >= self.deadline { return false; }
        self.used += 1;
        true
    }

    pub fn trace(
        &self, phase: &'static str, reason: &'static str, tasks: &[crate::runs::plan::PlanTask],
    ) -> BudgetTrace {
        BudgetTrace {
            phase, reason, timeout_seconds: self.timeout.as_secs(),
            max_model_turns: self.turn_limit, attempted_model_turns: self.used,
            task_labels: tasks.iter().take(24).map(|task| task.label.chars().take(200).collect()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn effective_timeout_never_exceeds_operator_cap_and_turns_are_counted() {
        let mut limits = RunBudget::new(Duration::from_secs(10), Some(&serde_json::json!({
            "timeoutSeconds": 500, "maxModelTurns": 2
        })));
        assert_eq!(limits.timeout, Duration::from_secs(10));
        assert!(limits.claim_turn());
        assert!(limits.claim_turn());
        assert!(!limits.claim_turn());
        assert!(!RunBudget::new(Duration::ZERO, None).claim_turn());
    }
}
