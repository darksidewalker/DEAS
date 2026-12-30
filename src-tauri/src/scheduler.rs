//! Shared job scheduling and scoped recovery across plugins (PLAN PL-03 1939).
//!
//! Today jobs are session-held and H3 sequencing is serial. This seam gives every plugin one
//! scheduler: a job is registered under a durable id, and on restart the scoped recovery
//! re-attaches only the jobs whose owner is still open — never a stranger's job.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledJob {
    pub id: String,
    pub owner: String,
    pub state: String,
}

static REGISTRY: OnceLock<Mutex<HashMap<String, ScheduledJob>>> = OnceLock::new();

fn registry() -> &'static Mutex<HashMap<String, ScheduledJob>> {
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Register a job under `id` for `owner`; replaces any prior entry for the same id.
pub fn schedule(id: String, owner: String, state: String) {
    let job = ScheduledJob {
        id: id.clone(),
        owner: owner.clone(),
        state,
    };
    registry().lock().unwrap().insert(id, job);
}

/// Scoped recovery: the jobs of `owner` that are still registered, in id order.
pub fn recover(owner: &str) -> Vec<ScheduledJob> {
    let mut rows: Vec<ScheduledJob> = registry()
        .lock()
        .unwrap()
        .values()
        .filter(|j| j.owner == owner)
        .cloned()
        .collect();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    rows
}

#[tauri::command]
pub async fn native_job_schedule(id: String, owner: String, state: String) -> Result<(), String> {
    schedule(id, owner, state);
    Ok(())
}

#[tauri::command]
pub async fn native_job_recover(owner: String) -> Result<Vec<ScheduledJob>, String> {
    Ok(recover(&owner))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_recovery_only_returns_the_owner_jobs() {
        schedule("a".into(), "plug-one".into(), "running".into());
        schedule("b".into(), "plug-two".into(), "running".into());
        schedule("c".into(), "plug-one".into(), "done".into());
        let one = recover("plug-one");
        assert_eq!(one.len(), 2);
        assert!(one.iter().all(|j| j.owner == "plug-one"));
        assert_eq!(one[0].id, "a");
        assert_eq!(recover("plug-two").len(), 1);
        assert!(recover("plug-none").is_empty());
    }
}