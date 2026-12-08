//! Workflows Claude Code (outil Workflow) : état d'une exécution, lu sur disque pour le
//! panneau Workflow. Claude Code n'expose rien d'autre ; tout vient de
//! `~/.claude/projects/<projet>/<session>/` :
//! - `workflows/scripts/<nom>-<runId>.js` : le script, écrit au lancement. Son `meta` donne
//!   le plan (phases, détail, modèle).
//! - `subagents/workflows/<runId>/journal.jsonl` : agents lancés (`started`) et rendus
//!   (`result`), écrit en direct.
//! - `subagents/workflows/<runId>/agent-<id>.meta.json` (écrit au lancement de l'agent :
//!   libellé, phase, modèle) et `agent-<id>.jsonl` (son transcript : dernier outil appelé).
//! - `workflows/<runId>.json` : le bilan, écrit à la fin seulement (statut, `log()`, totaux).
//!   Quand il existe, il fait foi.

mod meta;

pub use meta::{lire_meta, MetaScript, PhasePrevue};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

/// Exécution sans bilan et sans nouvelle depuis ce délai : en pause (limite d'usage) ou
/// abandonnée (session fermée). Le panneau le dit au lieu de la montrer « en cours ».
pub const DELAI_INACTIF_MS: i64 = 20 * 60 * 1000;

/// Entrées du journal de fin d'une exécution en cours (dernières fins d'agents).
const JOURNAL_MAX: usize = 6;

/// Session Claude d'un onglet (hooks SessionStart), telle que le front la retient.
#[derive(Debug, Clone, Deserialize)]
pub struct SessionClaude {
    pub id: String,
    pub cwd: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Statut {
    EnCours,
    /// Sans bilan ni nouvelle depuis `DELAI_INACTIF_MS`.
    Inactif,
    Termine,
    Interrompu,
    Echec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EtatPhase {
    Fait,
    EnCours,
    AVenir,
    /// Aucun agent, alors qu'une phase suivante a tourné ou que l'exécution est close.
    NonJouee,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EtatAgent {
    Fait,
    EnCours,
    Interrompu,
    Echec,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub id: String,
    pub libelle: String,
    pub modele: Option<String>,
    pub etat: EtatAgent,
    pub debut_ms: Option<i64>,
    pub fin_ms: Option<i64>,
    /// Dernier outil appelé (agent en cours).
    pub outil: Option<String>,
    /// Argument du dernier outil (en cours), ou début du compte rendu (fini).
    pub apercu: Option<String>,
}

/// Regroupement des agents d'une phase par préfixe de libellé (`vérif:2:3` → `vérif`) :
/// les étapes d'une phase (relire → vérifier → corriger), dans l'ordre d'apparition.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Etape {
    pub nom: String,
    pub faits: usize,
    pub actifs: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Phase {
    pub titre: String,
    pub detail: Option<String>,
    pub modele: Option<String>,
    pub etat: EtatPhase,
    pub debut_ms: Option<i64>,
    pub fin_ms: Option<i64>,
    pub etapes: Vec<Etape>,
    pub agents: Vec<Agent>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntreeJournal {
    pub ms: Option<i64>,
    pub texte: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub run_id: String,
    pub session_id: String,
    pub nom: String,
    pub description: Option<String>,
    pub statut: Statut,
    pub debut_ms: Option<i64>,
    pub fin_ms: Option<i64>,
    pub derniere_activite_ms: Option<i64>,
    pub phases: Vec<Phase>,
    pub nb_agents: usize,
    pub nb_actifs: usize,
    pub tokens: Option<u64>,
    /// `log()` du script (bilan) ou dernières fins d'agents (en cours), du plus récent au
    /// plus ancien pour ces dernières.
    pub journal: Vec<EntreeJournal>,
    pub script: Option<String>,
}

/// Dossier projet de Claude Code pour un cwd : tout caractère non alphanumérique devient `-`
/// (`/home/a.b/dev` → `-home-a-b-dev`).
pub fn slug_projet(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Un id de session sert de nom de dossier : rien d'autre que des alphanumériques et `-`.
fn id_valide(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Dossiers de session susceptibles de porter des workflows : ceux des sessions des
/// onglets, et toutes les sessions des projets des `cwds` (un workflow lancé avant un
/// `/clear` reste ainsi visible).
pub fn dossiers_sessions(
    projets: &Path,
    cwds: &[String],
    sessions: &[SessionClaude],
) -> Vec<PathBuf> {
    let mut vus = HashSet::new();
    let mut out = Vec::new();
    let mut projets_vus = HashSet::new();
    for s in sessions.iter().filter(|s| id_valide(&s.id)) {
        let d = projets.join(slug_projet(&s.cwd)).join(&s.id);
        if d.is_dir() && vus.insert(d.clone()) {
            out.push(d);
        }
    }
    let tous_cwds = cwds.iter().chain(sessions.iter().map(|s| &s.cwd));
    for cwd in tous_cwds {
        let p = projets.join(slug_projet(cwd));
        if !projets_vus.insert(p.clone()) {
            continue;
        }
        let Ok(lecture) = fs::read_dir(&p) else {
            continue;
        };
        for e in lecture.flatten() {
            let d = e.path();
            let a_des_runs = d.join("workflows").is_dir() || d.join("subagents/workflows").is_dir();
            if a_des_runs && vus.insert(d.clone()) {
                out.push(d);
            }
        }
    }
    out
}

/// Dossiers d'une même session dans tous les projets, `session` en tête. Une session qui
/// change de dossier en cours de route (entrée dans un worktree) écrit dans deux projets :
/// le script et le bilan sous le nouveau cwd, le journal et les agents sous celui du
/// lancement.
fn jumeaux(session: &Path) -> Vec<PathBuf> {
    let mut out = vec![session.to_path_buf()];
    let Some(id) = session.file_name().map(|n| n.to_string_lossy().to_string()) else {
        return out;
    };
    if !id_valide(&id) {
        return out;
    }
    let Some(projets) = session.parent().and_then(Path::parent) else {
        return out;
    };
    if let Ok(l) = fs::read_dir(projets) {
        for e in l.flatten() {
            let d = e.path().join(&id);
            if d != session && d.is_dir() {
                out.push(d);
            }
        }
    }
    out
}

/// Exécutions des dossiers de session, actives dans la `fenetre_ms` qui précède
/// `maintenant_ms`, les plus récentes d'abord (celles en cours en tête), `max` au plus.
pub fn runs(dossiers: &[PathBuf], maintenant_ms: i64, fenetre_ms: i64, max: usize) -> Vec<Run> {
    // Une session = tous ses dossiers, d'où qu'elle soit arrivée dans la liste.
    let mut sessions_vues = HashSet::new();
    let sessions: Vec<Vec<PathBuf>> = dossiers
        .iter()
        .filter(|d| sessions_vues.insert(d.file_name().map(|n| n.to_owned())))
        .map(|d| jumeaux(d))
        .collect();
    let mut candidats: Vec<(i64, &[PathBuf], String)> = Vec::new();
    for dirs in &sessions {
        for id in ids_runs(dirs) {
            if let Some(a) = activite_rapide(dirs, &id) {
                if a >= maintenant_ms - fenetre_ms {
                    candidats.push((a, dirs, id));
                }
            }
        }
    }
    candidats.sort_by_key(|c| std::cmp::Reverse(c.0));
    candidats.truncate(max);
    let mut out: Vec<Run> = candidats
        .into_iter()
        .filter_map(|(_, dirs, id)| lire_run_dans(dirs, &id, maintenant_ms))
        .collect();
    let rang = |r: &Run| match r.statut {
        Statut::EnCours => 0,
        _ => 1,
    };
    out.sort_by(|a, b| {
        rang(a)
            .cmp(&rang(b))
            .then(b.derniere_activite_ms.cmp(&a.derniere_activite_ms))
    });
    out
}

fn ids_runs(dirs: &[PathBuf]) -> Vec<String> {
    let mut ids = HashSet::new();
    for session in dirs {
        if let Ok(l) = fs::read_dir(session.join("subagents/workflows")) {
            for e in l.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with("wf_") && e.path().is_dir() {
                    ids.insert(n);
                }
            }
        }
        if let Ok(l) = fs::read_dir(session.join("workflows")) {
            for e in l.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if let Some(id) = n.strip_suffix(".json").filter(|s| s.starts_with("wf_")) {
                    ids.insert(id.to_string());
                }
            }
        }
        if let Ok(l) = fs::read_dir(session.join("workflows/scripts")) {
            for e in l.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if let Some(i) = n
                    .strip_suffix(".js")
                    .and_then(|s| s.rfind("wf_").map(|i| s[i..].to_string()))
                {
                    ids.insert(i);
                }
            }
        }
    }
    let mut v: Vec<String> = ids.into_iter().collect();
    v.sort();
    v
}

fn mtime_ms(p: &Path) -> Option<i64> {
    let t = fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_millis() as i64)
}

fn trouver_script(dirs: &[PathBuf], run: &str) -> Option<PathBuf> {
    let fin = format!("{run}.js");
    dirs.iter().find_map(|session| {
        fs::read_dir(session.join("workflows/scripts"))
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().ends_with(&fin))
            })
    })
}

/// Premier des dossiers de la session où `chemin` existe ; à défaut, sous le premier.
fn dans_session(dirs: &[PathBuf], chemin: &str) -> PathBuf {
    dirs.iter()
        .map(|d| d.join(chemin))
        .find(|p| p.exists())
        .unwrap_or_else(|| dirs[0].join(chemin))
}

/// Dernière activité connue sans ouvrir de fichier : bilan, journal, dossier, script.
fn activite_rapide(dirs: &[PathBuf], run: &str) -> Option<i64> {
    let dir = dans_session(dirs, &format!("subagents/workflows/{run}"));
    [
        Some(dans_session(dirs, &format!("workflows/{run}.json"))),
        Some(dir.join("journal.jsonl")),
        Some(dir),
        trouver_script(dirs, run),
    ]
    .into_iter()
    .flatten()
    .filter_map(|p| mtime_ms(&p))
    .max()
}

/// État d'une exécution : son bilan s'il existe, sinon reconstitué du journal et des agents.
/// Cherche dans tous les dossiers de la session (voir `jumeaux`).
pub fn lire_run(session: &Path, run: &str, maintenant_ms: i64) -> Option<Run> {
    lire_run_dans(&jumeaux(session), run, maintenant_ms)
}

fn lire_run_dans(dirs: &[PathBuf], run: &str, maintenant_ms: i64) -> Option<Run> {
    let session_id = dirs.first()?.file_name()?.to_string_lossy().to_string();
    let script = trouver_script(dirs, run);
    let meta = script
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|t| lire_meta(&t));
    let chemin_bilan = dans_session(dirs, &format!("workflows/{run}.json"));
    // Le bilan ne change plus une fois écrit : relu seulement s'il bouge.
    let bilan = en_cache(&BILANS, &chemin_bilan, || {
        fs::read_to_string(&chemin_bilan)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .map(|v| depuis_bilan(&v, run, meta.as_ref()))
    });
    let mut r = match bilan {
        Some(r) => r,
        None => depuis_journal(
            &dans_session(dirs, &format!("subagents/workflows/{run}")),
            run,
            meta.as_ref(),
            maintenant_ms,
        )?,
    };
    r.session_id = session_id;
    r.script = script.map(|p| p.to_string_lossy().to_string());
    if r.derniere_activite_ms.is_none() {
        r.derniere_activite_ms = activite_rapide(dirs, run);
    }
    Some(r)
}

/// Famille du modèle, comme l'interface l'affiche (`claude-sonnet-5-5`, `sonnet` → `Sonnet`).
pub fn modele_court(m: &str) -> String {
    let b = m.to_ascii_lowercase();
    for (k, v) in [
        ("opus", "Opus"),
        ("sonnet", "Sonnet"),
        ("haiku", "Haiku"),
        ("fable", "Fable"),
    ] {
        if b.contains(k) {
            return v.to_string();
        }
    }
    m.to_string()
}

fn depuis_bilan(v: &Value, run: &str, meta: Option<&MetaScript>) -> Run {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let n = |o: &Value, k: &str| o.get(k).and_then(Value::as_i64);
    let plan: Vec<PhasePrevue> = match v.get("phases").and_then(Value::as_array) {
        Some(l) => l
            .iter()
            .filter_map(|p| {
                let t = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
                Some(PhasePrevue {
                    titre: t("title")?,
                    detail: t("detail"),
                    modele: t("model"),
                })
            })
            .collect(),
        None => meta.map(|m| m.phases.clone()).unwrap_or_default(),
    };
    let bruts: Vec<(Option<String>, Agent)> = v
        .get("workflowProgress")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter(|p| p.get("type").and_then(Value::as_str) == Some("workflow_agent"))
                .map(|p| {
                    let t = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
                    let etat = match t("state").as_deref() {
                        Some("done") | Some("completed") => EtatAgent::Fait,
                        Some("failed") | Some("error") => EtatAgent::Echec,
                        _ => EtatAgent::Interrompu,
                    };
                    let debut = n(p, "startedAt");
                    let fin = debut.zip(n(p, "durationMs")).map(|(a, b)| a + b);
                    let apercu = t("resultPreview")
                        .filter(|x| !x.trim().is_empty())
                        .or_else(|| t("lastToolSummary").filter(|x| !x.trim().is_empty()))
                        .map(|x| resumer(&x));
                    let agent = Agent {
                        id: t("agentId").unwrap_or_default(),
                        libelle: t("label").unwrap_or_else(|| "agent".into()),
                        modele: t("model").map(|m| modele_court(&m)),
                        etat,
                        debut_ms: debut,
                        fin_ms: fin,
                        outil: None,
                        apercu,
                    };
                    (t("phaseTitle"), agent)
                })
                .collect()
        })
        .unwrap_or_default();
    let statut = match s("status").as_deref() {
        Some("killed") | Some("stopped") | Some("cancelled") | Some("aborted") => {
            Statut::Interrompu
        }
        Some("failed") | Some("error") => Statut::Echec,
        _ => Statut::Termine,
    };
    let debut = n(v, "startTime");
    let fin = debut.zip(n(v, "durationMs")).map(|(a, b)| a + b);
    let nb = bruts.len();
    let phases = assembler(&plan, bruts, true);
    Run {
        run_id: run.to_string(),
        session_id: String::new(),
        nom: s("workflowName")
            .or_else(|| meta.and_then(|m| m.nom.clone()))
            .unwrap_or_else(|| run.to_string()),
        description: meta
            .and_then(|m| m.description.clone())
            .or_else(|| s("summary")),
        statut,
        debut_ms: debut,
        fin_ms: fin,
        derniere_activite_ms: fin,
        phases,
        nb_agents: v
            .get("agentCount")
            .and_then(Value::as_u64)
            .map(|x| x as usize)
            .unwrap_or(nb),
        nb_actifs: 0,
        tokens: v.get("totalTokens").and_then(Value::as_u64),
        journal: v
            .get("logs")
            .and_then(Value::as_array)
            .map(|l| {
                l.iter()
                    .filter_map(Value::as_str)
                    .map(|t| EntreeJournal {
                        ms: None,
                        texte: t.to_string(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        script: None,
    }
}

fn depuis_journal(
    dir: &Path,
    run: &str,
    meta: Option<&MetaScript>,
    maintenant_ms: i64,
) -> Option<Run> {
    let journal = dir.join("journal.jsonl");
    let mut rendus = HashSet::new();
    if let Ok(t) = fs::read_to_string(&journal) {
        for l in t.lines() {
            let Ok(v) = serde_json::from_str::<Value>(l) else {
                continue;
            };
            if v.get("type").and_then(Value::as_str) == Some("result") {
                if let Some(id) = v.get("agentId").and_then(Value::as_str) {
                    rendus.insert(id.to_string());
                }
            }
        }
    }
    // Agents : un `agent-<id>.meta.json` par agent lancé, écrit à son lancement.
    let mut bruts: Vec<(Option<String>, Agent)> = Vec::new();
    let mut activite = mtime_ms(&journal);
    if let Ok(l) = fs::read_dir(dir) {
        for e in l.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            let Some(id) = n
                .strip_prefix("agent-")
                .and_then(|s| s.strip_suffix(".meta.json"))
            else {
                continue;
            };
            let m: Value = fs::read_to_string(e.path())
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or(Value::Null);
            let t = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_string);
            let transcript = dir.join(format!("agent-{id}.jsonl"));
            let maj = mtime_ms(&transcript);
            activite = activite.max(maj);
            let dernier = en_cache(&TRANSCRIPTS, &transcript, || {
                dernier_outil(&transcript).map(|(nom, entree)| {
                    let apercu = if outil_final(&nom) {
                        compte_rendu(&entree)
                    } else {
                        resume_entree(&nom, &entree)
                    };
                    (nom, apercu)
                })
            });
            let final_ = dernier.as_ref().is_some_and(|(nom, _)| outil_final(nom));
            let fait = rendus.contains(id) || final_;
            let (outil, apercu) = match (dernier, fait) {
                (Some((nom, apercu)), true) if outil_final(&nom) => (None, apercu),
                (Some((nom, apercu)), false) => (Some(nom), apercu),
                _ => (None, None),
            };
            let agent = Agent {
                id: id.to_string(),
                libelle: t("description").unwrap_or_else(|| id.to_string()),
                modele: t("model").map(|x| modele_court(&x)),
                etat: if fait {
                    EtatAgent::Fait
                } else {
                    EtatAgent::EnCours
                },
                debut_ms: mtime_ms(&e.path()),
                fin_ms: if fait { maj } else { None },
                outil,
                apercu,
            };
            bruts.push((t("workflowPhase"), agent));
        }
    }
    if bruts.is_empty() && activite.is_none() && meta.is_none() {
        return None;
    }
    let inactif = activite.is_some_and(|a| maintenant_ms - a > DELAI_INACTIF_MS);
    let statut = if inactif {
        Statut::Inactif
    } else {
        Statut::EnCours
    };
    let debut = bruts.iter().filter_map(|(_, a)| a.debut_ms).min();
    let mut fins: Vec<&Agent> = bruts
        .iter()
        .map(|(_, a)| a)
        .filter(|a| a.fin_ms.is_some())
        .collect();
    fins.sort_by_key(|a| std::cmp::Reverse(a.fin_ms));
    let journal_fins = fins
        .iter()
        .take(JOURNAL_MAX)
        .map(|a| EntreeJournal {
            ms: a.fin_ms,
            texte: format!("{} terminé", a.libelle),
        })
        .collect();
    let nb_agents = bruts.len();
    let nb_actifs = bruts
        .iter()
        .filter(|(_, a)| a.etat == EtatAgent::EnCours)
        .count();
    let plan = meta.map(|m| m.phases.clone()).unwrap_or_default();
    Some(Run {
        run_id: run.to_string(),
        session_id: String::new(),
        nom: meta
            .and_then(|m| m.nom.clone())
            .unwrap_or_else(|| run.to_string()),
        description: meta.and_then(|m| m.description.clone()),
        statut,
        debut_ms: debut,
        fin_ms: None,
        derniere_activite_ms: activite,
        phases: assembler(&plan, bruts, false),
        nb_agents,
        nb_actifs,
        tokens: None,
        journal: journal_fins,
        script: None,
    })
}

/// Lectures déjà faites, par fichier : le panneau sonde toutes les 2 s, et un workflow
/// compte des dizaines d'agents finis dont le transcript ne bouge plus. Clé : chemin ;
/// relu dès que sa taille ou sa date change.
type Cache<T> = OnceLock<Mutex<HashMap<PathBuf, ((u64, i64), T)>>>;
static TRANSCRIPTS: Cache<Option<(String, Option<String>)>> = OnceLock::new();
static BILANS: Cache<Option<Run>> = OnceLock::new();
/// Au-delà, le cache repart de zéro (exécutions anciennes oubliées).
const CACHE_MAX: usize = 4096;

fn en_cache<T: Clone>(cache: &Cache<T>, p: &Path, calcul: impl FnOnce() -> T) -> T {
    let Some(sig) = fs::metadata(p)
        .ok()
        .map(|m| (m.len(), mtime_ms(p).unwrap_or(0)))
    else {
        return calcul();
    };
    let m = cache.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((s, v)) = m.lock().ok().and_then(|g| g.get(p).cloned()) {
        if s == sig {
            return v;
        }
    }
    let v = calcul();
    if let Ok(mut g) = m.lock() {
        if g.len() >= CACHE_MAX {
            g.clear();
        }
        g.insert(p.to_path_buf(), (sig, v.clone()));
    }
    v
}

/// Outil par lequel un agent de workflow rend son résultat : il a fini.
fn outil_final(nom: &str) -> bool {
    nom == "StructuredOutput" || nom == "SubagentHandback"
}

/// Dernier appel d'outil d'un transcript (`assistant` → `tool_use`), lu depuis la fin : les
/// lignes peuvent peser des centaines de Ko, la fenêtre s'élargit si rien n'y est trouvé.
fn dernier_outil(transcript: &Path) -> Option<(String, Value)> {
    let taille = fs::metadata(transcript).ok()?.len();
    for fenetre in [256 * 1024u64, 2 * 1024 * 1024] {
        let mut f = fs::File::open(transcript).ok()?;
        let debut = taille.saturating_sub(fenetre);
        f.seek(SeekFrom::Start(debut)).ok()?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).ok()?;
        let texte = String::from_utf8_lossy(&buf);
        // La première ligne est tronquée si on n'a pas lu depuis le début.
        let lignes: Vec<&str> = texte.lines().skip(usize::from(debut > 0)).collect();
        for l in lignes.iter().rev() {
            if !l.contains("\"tool_use\"") {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(l) else {
                continue;
            };
            if v.get("type").and_then(Value::as_str) != Some("assistant") {
                continue;
            }
            let contenu = v.pointer("/message/content").and_then(Value::as_array);
            if let Some(u) = contenu.and_then(|c| {
                c.iter()
                    .rev()
                    .find(|x| x.get("type").and_then(Value::as_str) == Some("tool_use"))
            }) {
                let nom = u.get("name").and_then(Value::as_str)?.to_string();
                return Some((nom, u.get("input").cloned().unwrap_or(Value::Null)));
            }
        }
        if debut == 0 {
            break;
        }
    }
    None
}

/// Première valeur texte d'un JSON tronqué (`{"dossier":"/x/y","n":2…` → `/x/y`) : l'aperçu
/// d'un résultat structuré, coupé par Claude Code, ne se relit pas comme du JSON.
fn premiere_valeur_json(t: &str) -> Option<String> {
    let mut reste = t;
    while let Some(i) = reste.find("\":") {
        reste = &reste[i + 2..];
        let v = reste.trim_start();
        if let Some(v) = v.strip_prefix('"') {
            let mut s = String::new();
            let mut ch = v.chars();
            while let Some(c) = ch.next() {
                match c {
                    '"' => break,
                    '\\' => {
                        if let Some(e) = ch.next() {
                            s.push(if e == 'n' { ' ' } else { e });
                        }
                    }
                    c => s.push(c),
                }
            }
            if s.trim().chars().count() >= 3 {
                return Some(s);
            }
        }
    }
    None
}

/// Une ligne lisible : espaces repliés, 140 caractères au plus. Un aperçu JSON est réduit
/// à sa première valeur texte.
fn resumer(t: &str) -> String {
    let t = t.trim_start();
    if t.starts_with('{') || t.starts_with('[') {
        if let Some(v) = premiere_valeur_json(t) {
            return resumer(&v);
        }
    }
    let l = t
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.chars().all(|c| c == '#' || c == '-' || c == '='))
        .unwrap_or("");
    let l = l.trim_start_matches('#').trim();
    let plie: String = l.split_whitespace().collect::<Vec<_>>().join(" ");
    if plie.chars().count() > 140 {
        format!("{}…", plie.chars().take(139).collect::<String>())
    } else {
        plie
    }
}

/// Les deux derniers segments d'un chemin (`…/mobile/src/app/new.tsx` → `app/new.tsx`).
fn chemin_court(p: &str) -> String {
    let segs: Vec<&str> = p.trim_end_matches('/').rsplit('/').take(2).collect();
    segs.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// `cd /chemin && make test` → `make test` (`cd` seul : inchangé).
fn sans_cd(commande: &str) -> &str {
    let c = commande.trim_start();
    if !c.starts_with("cd ") {
        return c;
    }
    match c.find("&&").or_else(|| c.find(';')) {
        Some(i) => {
            let suite = c[i..].trim_start_matches(['&', ';']).trim_start();
            if suite.is_empty() {
                c
            } else {
                suite
            }
        }
        None => c,
    }
}

/// Argument parlant d'un appel d'outil, pour un agent en cours.
fn resume_entree(nom: &str, entree: &Value) -> Option<String> {
    let s = |k: &str| {
        entree
            .get(k)
            .and_then(Value::as_str)
            .filter(|x| !x.trim().is_empty())
    };
    let t = if let Some(c) = s("command") {
        // Une commande dit ce qu'elle fait par sa description ; à défaut, sans le `cd` qui
        // l'ouvre presque toujours (le dossier du worktree, toujours le même).
        s("description")
            .map(str::to_string)
            .unwrap_or_else(|| sans_cd(c).to_string())
    } else if let Some(p) = s("file_path").or_else(|| s("notebook_path")) {
        let mut c = chemin_court(p);
        if nom == "Grep" || nom == "Glob" {
            if let Some(m) = s("pattern") {
                c = format!("{m} · {c}");
            }
        }
        c
    } else if let Some(m) = s("pattern") {
        match s("path") {
            Some(p) => format!("{m} · {}", chemin_court(p)),
            None => m.to_string(),
        }
    } else {
        [
            "description",
            "url",
            "query",
            "skill",
            "prompt",
            "message",
            "path",
        ]
        .iter()
        .find_map(|k| s(k))
        .map(str::to_string)
        .or_else(|| premiere_chaine(entree))?
    };
    Some(resumer(&t))
}

/// Début du compte rendu d'un agent fini (`SubagentHandback.message`, ou la première
/// chaîne du résultat structuré).
fn compte_rendu(entree: &Value) -> Option<String> {
    entree
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| premiere_chaine(entree))
        .map(|t| resumer(&t))
        .filter(|t| !t.is_empty())
}

fn premiere_chaine(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Array(l) => l.iter().find_map(premiere_chaine),
        Value::Object(o) => o.values().find_map(premiere_chaine),
        _ => None,
    }
}

/// Range les agents dans les phases du plan (puis celles qu'il ne déclarait pas) et en
/// déduit l'état de chaque phase. `close` : l'exécution est finie (bilan écrit).
fn assembler(plan: &[PhasePrevue], bruts: Vec<(Option<String>, Agent)>, close: bool) -> Vec<Phase> {
    const SANS_PHASE: &str = "Sans phase";
    let mut ordre: Vec<PhasePrevue> = plan.to_vec();
    for (p, _) in &bruts {
        let titre = p.clone().unwrap_or_else(|| SANS_PHASE.to_string());
        if !ordre.iter().any(|x| x.titre == titre) {
            ordre.push(PhasePrevue {
                titre,
                detail: None,
                modele: None,
            });
        }
    }
    let mut par_phase: Vec<Vec<Agent>> = vec![Vec::new(); ordre.len()];
    for (p, a) in bruts {
        let titre = p.unwrap_or_else(|| SANS_PHASE.to_string());
        if let Some(i) = ordre.iter().position(|x| x.titre == titre) {
            par_phase[i].push(a);
        }
    }
    let derniere = par_phase.iter().rposition(|a| !a.is_empty());
    ordre
        .into_iter()
        .zip(par_phase)
        .enumerate()
        .map(|(i, (p, mut agents))| {
            agents.sort_by(|a, b| a.debut_ms.cmp(&b.debut_ms).then(a.libelle.cmp(&b.libelle)));
            let actif = agents.iter().any(|a| a.etat == EtatAgent::EnCours);
            let etat = match (agents.is_empty(), derniere) {
                (false, _) if actif => EtatPhase::EnCours,
                (false, Some(k)) if i < k || close => EtatPhase::Fait,
                (false, _) => EtatPhase::EnCours,
                (true, Some(k)) if i < k => EtatPhase::NonJouee,
                (true, _) if close => EtatPhase::NonJouee,
                (true, _) => EtatPhase::AVenir,
            };
            let mut etapes: Vec<Etape> = Vec::new();
            for a in &agents {
                let nom = a.libelle.split(':').next().unwrap_or("").trim().to_string();
                let e = match etapes.iter_mut().position(|e| e.nom == nom) {
                    Some(j) => &mut etapes[j],
                    None => {
                        etapes.push(Etape {
                            nom,
                            faits: 0,
                            actifs: 0,
                            total: 0,
                        });
                        etapes.last_mut().expect("ajoutée")
                    }
                };
                e.total += 1;
                match a.etat {
                    EtatAgent::Fait => e.faits += 1,
                    EtatAgent::EnCours => e.actifs += 1,
                    _ => {}
                }
            }
            let debut = agents.iter().filter_map(|a| a.debut_ms).min();
            let fin = if etat == EtatPhase::Fait {
                agents.iter().filter_map(|a| a.fin_ms).max()
            } else {
                None
            };
            Phase {
                titre: p.titre,
                detail: p.detail,
                modele: p.modele.map(|m| modele_court(&m)),
                etat,
                debut_ms: debut,
                fin_ms: fin,
                etapes,
                agents,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
