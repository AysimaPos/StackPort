use tauri::State;

use crate::core::errors::AppResult;
use crate::core::jobs::JobInfo;
use crate::core::state::AppState;

#[tauri::command]
pub async fn jobs_list(state: State<'_, AppState>) -> AppResult<Vec<JobInfo>> {
    Ok(state.jobs.list())
}

#[tauri::command]
pub async fn jobs_get(state: State<'_, AppState>, id: String) -> AppResult<Option<JobInfo>> {
    Ok(state.jobs.get(&id))
}

#[tauri::command]
pub async fn jobs_cancel(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state.jobs.cancel(&id)
}
