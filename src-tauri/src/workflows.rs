//! Commande Tauri du panneau Workflow : état des workflows Claude Code d'un espace, lu
//! sur disque par `terminials_core::workflows` (aucun écrit, rien n'est lancé).

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use terminials_core::workflows::{self, Run, SessionClaude};

/// Exécutions montrées : celles des 3 derniers jours, 6 au plus.
const FENETRE_MS: i64 = 3 * 24 * 3600 * 1000;
const MAX_RUNS: usize = 6;

/// Workflows des sessions Claude d'un espace : celles de ses onglets, et toutes celles des
/// projets de ses dossiers. Les plus récents d'abord, ceux en cours en tête.
#[tauri::command]
pub async fn workflows_espace(
    cwds: Vec<String>,
    sessions: Vec<SessionClaude>,
) -> Result<Vec<Run>, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME introuvable".to_string())?;
    let projets = PathBuf::from(home).join(".claude/projects");
    tauri::async_runtime::spawn_blocking(move || {
        let maintenant = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let dossiers = workflows::dossiers_sessions(&projets, &cwds, &sessions);
        workflows::runs(&dossiers, maintenant, FENETRE_MS, MAX_RUNS)
    })
    .await
    .map_err(|e| format!("lecture des workflows interrompue : {e}"))
}
