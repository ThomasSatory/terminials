use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn maintenant() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

const SCRIPT: &str = r#"export const meta = {
  name: 'revue-lot',
  description: 'Revue du lot',
  phases: [
    { title: 'Comprendre', detail: 'lecteurs', model: 'sonnet' },
    { title: 'Revue', detail: 'relire, vérifier', model: 'sonnet' },
    { title: 'Captures' },
  ],
}
"#;

fn ligne_outil(nom: &str, entree: serde_json::Value) -> String {
    serde_json::json!({
        "type": "assistant",
        "timestamp": "2026-11-25T13:54:25.778Z",
        "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "t", "name": nom, "input": entree}]}
    })
    .to_string()
}

fn agent(dir: &Path, id: &str, libelle: &str, phase: &str, transcript: &[String]) {
    fs::write(
        dir.join(format!("agent-{id}.meta.json")),
        serde_json::json!({"description": libelle, "workflowPhase": phase, "model": "sonnet"})
            .to_string(),
    )
    .unwrap();
    let mut t = String::from(
        "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"consigne\"}}\n",
    );
    for l in transcript {
        t.push_str(l);
        t.push('\n');
    }
    fs::write(dir.join(format!("agent-{id}.jsonl")), t).unwrap();
}

/// Session avec une exécution en cours : 2 lecteurs finis, une vérif en cours.
fn session_en_cours(projets: &Path) -> PathBuf {
    let session = projets
        .join(slug_projet("/home/moi/dev/app"))
        .join("sess-1");
    let run = session.join("subagents/workflows/wf_abc-123");
    fs::create_dir_all(&run).unwrap();
    fs::create_dir_all(session.join("workflows/scripts")).unwrap();
    fs::write(
        session.join("workflows/scripts/revue-lot-wf_abc-123.js"),
        SCRIPT,
    )
    .unwrap();
    agent(
        &run,
        "a1",
        "lire:profil",
        "Comprendre",
        &[ligne_outil(
            "Read",
            serde_json::json!({"file_path": "/x/y/z.ts"}),
        )],
    );
    agent(
        &run,
        "a2",
        "lire:e2e",
        "Comprendre",
        &[ligne_outil(
            "SubagentHandback",
            serde_json::json!({"message": "## Compte rendu\n\nCARTOGRAPHIE des tests"}),
        )],
    );
    agent(
        &run,
        "a3",
        "vérif:2:3",
        "Revue",
        &[ligne_outil(
            "Bash",
            serde_json::json!({"command": "./gradlew test --tests Planning*\n"}),
        )],
    );
    fs::write(
        run.join("journal.jsonl"),
        [
            r#"{"type":"launched"}"#,
            r#"{"type":"started","key":"k1","agentId":"a1","label":"lire:profil","phase":"Comprendre"}"#,
            r#"{"type":"result","key":"k1","agentId":"a1","result":{"points":[]}}"#,
        ]
        .join("\n"),
    )
    .unwrap();
    session
}

#[test]
fn slug_comme_claude_code() {
    assert_eq!(
        slug_projet("/home/jean.dupont@exemple.local/dev/terminals"),
        "-home-jean-dupont-exemple-local-dev-terminals"
    );
    assert_eq!(
        slug_projet("/a/b/.claude/worktrees/X-1"),
        "-a-b--claude-worktrees-X-1"
    );
}

#[test]
fn reconstitue_une_execution_en_cours() {
    let d = tempfile::tempdir().unwrap();
    let session = session_en_cours(d.path());
    let r = lire_run(&session, "wf_abc-123", maintenant()).unwrap();
    assert_eq!(r.nom, "revue-lot");
    assert_eq!(r.session_id, "sess-1");
    assert_eq!(r.statut, Statut::EnCours);
    assert_eq!((r.nb_agents, r.nb_actifs), (3, 1));
    let etats: Vec<EtatPhase> = r.phases.iter().map(|p| p.etat).collect();
    assert_eq!(
        etats,
        vec![EtatPhase::Fait, EtatPhase::EnCours, EtatPhase::AVenir]
    );
    assert_eq!(r.phases[0].modele.as_deref(), Some("Sonnet"));

    let comprendre = &r.phases[0];
    assert_eq!(
        comprendre.etapes,
        vec![Etape {
            nom: "lire".into(),
            faits: 2,
            actifs: 0,
            total: 2
        }]
    );
    // Fini par le journal (result) ou par son outil de rendu.
    let e2e = comprendre.agents.iter().find(|a| a.id == "a2").unwrap();
    assert_eq!(e2e.etat, EtatAgent::Fait);
    assert_eq!(e2e.apercu.as_deref(), Some("Compte rendu"));

    let verif = &r.phases[1].agents[0];
    assert_eq!(verif.etat, EtatAgent::EnCours);
    assert_eq!(verif.outil.as_deref(), Some("Bash"));
    assert_eq!(
        verif.apercu.as_deref(),
        Some("./gradlew test --tests Planning*")
    );
    assert_eq!(verif.modele.as_deref(), Some("Sonnet"));
    assert_eq!(r.journal.len(), 2);
}

#[test]
fn sans_nouvelle_l_execution_est_inactive() {
    let d = tempfile::tempdir().unwrap();
    let session = session_en_cours(d.path());
    let r = lire_run(
        &session,
        "wf_abc-123",
        maintenant() + DELAI_INACTIF_MS + 60_000,
    )
    .unwrap();
    assert_eq!(r.statut, Statut::Inactif);
}

#[test]
fn le_bilan_fait_foi() {
    let d = tempfile::tempdir().unwrap();
    let session = session_en_cours(d.path());
    let bilan = serde_json::json!({
        "runId": "wf_abc-123",
        "workflowName": "revue-lot",
        "status": "killed",
        "startTime": 1000,
        "durationMs": 5000,
        "totalTokens": 1234,
        "agentCount": 2,
        "logs": ["Spec : 21 points"],
        "phases": [{"title": "Comprendre", "model": "sonnet"}, {"title": "Revue"}, {"title": "Captures"}],
        "workflowProgress": [
            {"type": "workflow_phase", "index": 1, "title": "Comprendre"},
            {"type": "workflow_agent", "label": "lire:profil", "phaseTitle": "Comprendre", "agentId": "a1",
             "model": "claude-sonnet-5-5", "state": "done", "startedAt": 1000, "durationMs": 2000,
             "resultPreview": "CARTOGRAPHIE (worktree)\nsuite"},
            {"type": "workflow_agent", "label": "vérif:1:1", "phaseTitle": "Revue", "agentId": "a3",
             "model": "claude-opus-5-5", "state": "killed", "startedAt": 3000}
        ]
    });
    fs::write(session.join("workflows/wf_abc-123.json"), bilan.to_string()).unwrap();
    let r = lire_run(&session, "wf_abc-123", maintenant()).unwrap();
    assert_eq!(r.statut, Statut::Interrompu);
    assert_eq!(
        (r.debut_ms, r.fin_ms, r.tokens),
        (Some(1000), Some(6000), Some(1234))
    );
    assert_eq!(
        r.journal,
        vec![EntreeJournal {
            ms: None,
            texte: "Spec : 21 points".into()
        }]
    );
    let etats: Vec<EtatPhase> = r.phases.iter().map(|p| p.etat).collect();
    assert_eq!(
        etats,
        vec![EtatPhase::Fait, EtatPhase::Fait, EtatPhase::NonJouee]
    );
    let a1 = &r.phases[0].agents[0];
    assert_eq!(
        (a1.fin_ms, a1.apercu.as_deref()),
        (Some(3000), Some("CARTOGRAPHIE (worktree)"))
    );
    assert_eq!(r.phases[1].agents[0].etat, EtatAgent::Interrompu);
    assert_eq!(r.phases[1].agents[0].modele.as_deref(), Some("Opus"));
}

#[test]
fn trouve_les_executions_d_un_espace() {
    let d = tempfile::tempdir().unwrap();
    let projets = d.path();
    session_en_cours(projets);
    // Une autre session du même projet, sans workflow : ignorée.
    fs::create_dir_all(
        projets
            .join(slug_projet("/home/moi/dev/app"))
            .join("sess-2"),
    )
    .unwrap();
    // Un id de session hostile ne sort pas du dossier des projets.
    let hostile = SessionClaude {
        id: "../../etc".into(),
        cwd: "/home/moi/dev/app".into(),
    };
    let dossiers = dossiers_sessions(projets, &["/home/moi/dev/app".to_string()], &[hostile]);
    assert_eq!(dossiers.len(), 1);
    let r = runs(&dossiers, maintenant(), 3_600_000, 5);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].run_id, "wf_abc-123");
    // Hors de la fenêtre : rien.
    assert!(runs(&dossiers, maintenant() + 7_200_000, 3_600_000, 5).is_empty());
}

/// Session entrée dans un worktree en cours de route : le script part sous le projet du
/// worktree, le journal reste sous celui du lancement. Le run est lu en entier, une seule
/// fois, que l'espace pointe sur l'un, l'autre ou les deux.
#[test]
fn session_repartie_sur_deux_projets() {
    let d = tempfile::tempdir().unwrap();
    let projets = d.path();
    let session = session_en_cours(projets);
    let wt = "/home/moi/dev/app/.claude/worktrees/lot";
    let scripts = projets.join(slug_projet(wt)).join("sess-1/workflows/scripts");
    fs::create_dir_all(&scripts).unwrap();
    fs::rename(
        session.join("workflows/scripts/revue-lot-wf_abc-123.js"),
        scripts.join("revue-lot-wf_abc-123.js"),
    )
    .unwrap();
    fs::remove_dir_all(session.join("workflows")).unwrap();

    for cwds in [
        vec![wt.to_string()],
        vec!["/home/moi/dev/app".to_string()],
        vec![wt.to_string(), "/home/moi/dev/app".to_string()],
    ] {
        let dossiers = dossiers_sessions(projets, &cwds, &[]);
        let r = runs(&dossiers, maintenant(), 3_600_000, 5);
        assert_eq!(r.len(), 1, "{cwds:?}");
        assert_eq!(r[0].nom, "revue-lot", "{cwds:?}");
        assert_eq!(r[0].session_id, "sess-1");
        assert_eq!(r[0].nb_agents, 3, "{cwds:?}");
        assert_eq!(r[0].phases.len(), 3, "{cwds:?}");
    }
}

#[test]
fn resume_des_appels_d_outil() {
    let e = serde_json::json!({"pattern": "onError", "path": "/r/mobile/src"});
    assert_eq!(
        resume_entree("Grep", &e).as_deref(),
        Some("onError · mobile/src")
    );
    let e = serde_json::json!({"command": "cd /home/x/wt && ./gradlew test"});
    assert_eq!(resume_entree("Bash", &e).as_deref(), Some("./gradlew test"));
    let e = serde_json::json!({"command": "cd /x; npm run e2e", "description": "Lance les e2e"});
    assert_eq!(resume_entree("Bash", &e).as_deref(), Some("Lance les e2e"));
    assert_eq!(sans_cd("cd /x; ls"), "ls");
    assert_eq!(sans_cd("cd /x"), "cd /x");
    let e = serde_json::json!({"file_path": "/r/docs/DECISIONS.md"});
    assert_eq!(
        resume_entree("Read", &e).as_deref(),
        Some("docs/DECISIONS.md")
    );
    let long = "x".repeat(300);
    assert_eq!(resumer(&long).chars().count(), 140);
    assert_eq!(modele_court("claude-haiku-5-5"), "Haiku");
    assert_eq!(
        resumer(r#"{"dossier":"/x/poc","version":"v1.0.2 (rele"#),
        "/x/poc"
    );
    assert_eq!(
        resumer(r#"{"points":[{"classe":"à trancher","n":1"#),
        "à trancher"
    );
}
