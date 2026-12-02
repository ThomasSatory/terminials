import { useEffect, useRef, useState } from "react";
import type { Workspace } from "../../store/workspace";
import { runAffiche, useWorkflowsStore } from "../../store/workflows";
import {
  agentsALister,
  avancementPhase,
  dureeCourte,
  dureePhase,
  dureeRun,
  heureCourte,
  libelleStatut,
  modelesPhase,
  nombreCourt,
  phaseCourante,
  type AgentWf,
  type EtapeWf,
  type PhaseWf,
  type RunWf,
} from "../../lib/workflows";
import { pluriel } from "../../lib/pluriel";
import { IconButton } from "../ui/IconButton";
import "../../styles/workflow.css";

/** Retrait de la pile des terminaux quand le panneau est ouvert : sa largeur (420 px) et
    ses marges (16 px de chaque côté, cf. styles/workflow.css). */
export const RETRAIT_PANNEAU_WORKFLOW = 452;

/** Agents listés d'emblée dans une phase ouverte. */
const AGENTS_VISIBLES = 8;

/** Heure courante, rafraîchie toutes les `pas` ms (durées « depuis »). */
function useMaintenant(pas: number): number {
  const [t, setT] = useState(() => Date.now());
  useEffect(() => {
    const id = setInterval(() => setT(Date.now()), pas);
    return () => clearInterval(id);
  }, [pas]);
  return t;
}

/**
 * Panneau Workflow (maquette A « ligne de métro ») : le plan du workflow de l'espace,
 * une station par phase, la phase en cours ouverte sur ses étapes et ses agents.
 */
export function PanneauWorkflow({ ws, bas }: { ws: Workspace; bas: string }) {
  const runs = useWorkflowsStore((s) => s.runs[ws.id]);
  const choix = useWorkflowsStore((s) => s.choix[ws.id]);
  const choisir = useWorkflowsStore((s) => s.choisir);
  const fermer = useWorkflowsStore((s) => s.fermerPanneau);
  const maintenant = useMaintenant(5000);
  const run = runAffiche(runs, choix);

  return (
    <aside className="wf-panneau" aria-label="Panneau workflow" style={{ bottom: bas }}>
      <div className="wf-entete">
        <div className="wf-entete-ligne">
          <span className="wf-intertitre">Workflow</span>
          {run && <PastilleStatut run={run} maintenant={maintenant} />}
          <span className="wf-ressort" />
          <IconButton label="Fermer le panneau workflow" title="Fermer (Ctrl+Maj+F)" forme="carre" taille={26} onClick={fermer}>
            <svg aria-hidden="true" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round">
              <path d="M3 3 L9 9 M9 3 L3 9" />
            </svg>
          </IconButton>
        </div>
        {run && (
          <>
            {runs && runs.length > 1 ? (
              <select
                className="wf-choix"
                aria-label="Exécution affichée"
                value={run.runId}
                onChange={(e) => choisir(ws.id, e.target.value)}
              >
                {runs.map((r) => (
                  <option key={r.runId} value={r.runId}>
                    {r.nom}
                    {r.debutMs !== null ? ` · ${heureCourte(r.debutMs)}` : ""}
                    {r.statut === "en_cours" ? " · en cours" : ""}
                  </option>
                ))}
              </select>
            ) : (
              <span className="wf-nom">{run.nom}</span>
            )}
            {run.description && <span className="wf-description">{run.description}</span>}
            <BarreAvancement run={run} />
            <Chiffres run={run} maintenant={maintenant} />
          </>
        )}
      </div>

      {runs === undefined ? (
        <p className="wf-vide">Lecture…</p>
      ) : run === null ? (
        <div className="wf-vide">
          <p>Aucun workflow dans cet espace ces trois derniers jours.</p>
          <p className="wf-vide-aide">
            Lancez-en un depuis Claude Code : son plan et son avancement s’afficheront ici.
          </p>
        </div>
      ) : (
        <>
          <Ligne key={run.runId} run={run} maintenant={maintenant} />
          <Journal run={run} />
        </>
      )}
    </aside>
  );
}

function PastilleStatut({ run, maintenant }: { run: RunWf; maintenant: number }) {
  return (
    <span className="wf-statut" data-statut={run.statut}>
      {run.statut === "en_cours" && <span className="wf-rond-tournant" aria-hidden="true" />}
      {libelleStatut(run, maintenant)}
    </span>
  );
}

function BarreAvancement({ run }: { run: RunWf }) {
  if (run.phases.length === 0) return null;
  const faites = run.phases.filter((p) => p.etat === "fait").length;
  return (
    <div className="wf-avancement" role="img" aria-label={`${pluriel(faites, "phase faite", "phases faites")} sur ${run.phases.length}`}>
      {run.phases.map((p, i) => (
        <span
          key={i}
          className="wf-segment"
          data-etat={p.etat}
          style={{ ["--avancement" as string]: `${Math.round(avancementPhase(p) * 100)}%` }}
        />
      ))}
    </div>
  );
}

function Chiffres({ run, maintenant }: { run: RunWf; maintenant: number }) {
  const duree = dureeRun(run, maintenant);
  return (
    <div className="wf-chiffres">
      {duree !== null && (
        <span>
          <b>{dureeCourte(duree)}</b> {run.statut === "en_cours" ? "écoulées" : "au total"}
        </span>
      )}
      <span>
        <b>{run.nbAgents}</b> {run.nbAgents > 1 ? "agents" : "agent"}
        {run.nbActifs > 0 && ` · ${pluriel(run.nbActifs, "actif")}`}
      </span>
      {run.tokens !== null && (
        <span>
          <b>{nombreCourt(run.tokens)}</b> tokens
        </span>
      )}
    </div>
  );
}

/** La ligne de métro : une station par phase. */
function Ligne({ run, maintenant }: { run: RunWf; maintenant: number }) {
  const courante = phaseCourante(run);
  const [ouvertes, setOuvertes] = useState<Set<number>>(() => new Set(courante >= 0 ? [courante] : []));
  // La phase en cours change : elle s'ouvre (les autres restent comme on les a laissées).
  useEffect(() => {
    if (courante >= 0) setOuvertes((o) => (o.has(courante) ? o : new Set(o).add(courante)));
  }, [courante]);
  // Les phases faites passent au-dessus : la ligne défile jusqu'à la phase courante (à
  // l'ouverture, puis à chaque changement de phase), sans bouger si elle est déjà en vue.
  const ligneRef = useRef<HTMLOListElement>(null);
  useEffect(() => {
    const ol = ligneRef.current;
    const st = ol?.querySelector<HTMLElement>("[data-courante]");
    if (!ol || !st) return;
    const haut = st.offsetTop - ol.offsetTop;
    if (haut < ol.scrollTop || haut + Math.min(st.offsetHeight, ol.clientHeight) > ol.scrollTop + ol.clientHeight) {
      ol.scrollTop = Math.max(0, haut - 8);
    }
  }, [courante]);
  const basculer = (i: number) =>
    setOuvertes((o) => {
      const n = new Set(o);
      if (n.has(i)) n.delete(i);
      else n.add(i);
      return n;
    });

  return (
    <ol className="wf-ligne" aria-label="Plan du workflow" ref={ligneRef}>
      {run.phases.map((p, i) => (
        <Station
          key={`${i}-${p.titre}`}
          numero={i + 1}
          phase={p}
          derniere={i === run.phases.length - 1}
          courante={i === courante}
          ouverte={ouvertes.has(i)}
          basculer={() => basculer(i)}
          maintenant={maintenant}
        />
      ))}
    </ol>
  );
}

function Station({
  numero,
  phase,
  derniere,
  courante,
  ouverte,
  basculer,
  maintenant,
}: {
  numero: number;
  phase: PhaseWf;
  derniere: boolean;
  courante: boolean;
  ouverte: boolean;
  basculer: () => void;
  maintenant: number;
}) {
  const duree = dureePhase(phase, maintenant);
  const modeles = modelesPhase(phase);
  const n = phase.agents.length;
  const meta =
    phase.etat === "a_venir"
      ? ["à venir", modeles].filter(Boolean).join(" · ")
      : phase.etat === "non_jouee"
        ? "non jouée"
        : [
            pluriel(n, "agent"),
            modeles,
            duree !== null ? (phase.etat === "en_cours" ? `depuis ${dureeCourte(duree)}` : dureeCourte(duree)) : null,
          ]
            .filter(Boolean)
            .join(" · ");
  const ouvrable = n > 0;
  const titre = (
    <>
      <span className="wf-station-titre">
        {numero} · {phase.titre}
      </span>
      <span className="wf-ressort" />
      <span className="wf-station-meta">{meta}</span>
    </>
  );

  return (
    <li className="wf-station" data-etat={phase.etat} data-ouverte={ouverte || undefined} data-courante={courante || undefined}>
      <div className="wf-rail" aria-hidden="true">
        <span className="wf-noeud">
          {phase.etat === "fait" && (
            <svg width="10" height="10" viewBox="0 0 10 10">
              <path d="M2 5.2 L4.2 7.3 L8 2.9" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          )}
        </span>
        {!derniere && <span className="wf-troncon" />}
      </div>
      <div className="wf-station-corps">
        {ouvrable ? (
          <button type="button" className="wf-station-tete" aria-expanded={ouverte} onClick={basculer}>
            {titre}
          </button>
        ) : (
          <div className="wf-station-tete">{titre}</div>
        )}
        {(!ouverte || !ouvrable) && phase.detail && (
          <div className="wf-station-detail" title={phase.detail}>
            {phase.detail}
          </div>
        )}
        {ouverte && ouvrable && <DetailPhase phase={phase} maintenant={maintenant} />}
      </div>
    </li>
  );
}

function DetailPhase({ phase, maintenant }: { phase: PhaseWf; maintenant: number }) {
  const [tout, setTout] = useState(false);
  const { visibles, caches } = agentsALister(phase, tout ? Infinity : AGENTS_VISIBLES);
  return (
    <div className="wf-detail">
      {phase.detail && <div className="wf-station-detail">{phase.detail}</div>}
      {phase.etapes.length > 1 && <Etapes etapes={phase.etapes} />}
      <ul className="wf-agents" aria-label={`Agents de la phase ${phase.titre}`}>
        {visibles.map((a) => (
          <LigneAgent key={a.id} agent={a} maintenant={maintenant} />
        ))}
      </ul>
      {(caches > 0 || tout) && (
        <button type="button" className="wf-lien" onClick={() => setTout((t) => !t)}>
          {tout ? "Réduire" : `Voir les ${caches} autres`}
        </button>
      )}
    </div>
  );
}

/** Étapes de la phase (agents regroupés par préfixe de libellé), dans l'ordre. */
function Etapes({ etapes }: { etapes: EtapeWf[] }) {
  return (
    <div className="wf-etapes">
      {etapes.map((e, i) => {
        const etat = e.actifs > 0 ? "en_cours" : e.faits === e.total ? "fait" : "autre";
        return (
          <span key={e.nom} className="wf-etape-groupe">
            {i > 0 && (
              <svg className="wf-fleche" aria-hidden="true" width="14" height="8" viewBox="0 0 14 8" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round">
                <path d="M1 4 L11 4 M8.5 1.5 L11 4 L8.5 6.5" />
              </svg>
            )}
            <span className="wf-etape" data-etat={etat}>
              {etat === "en_cours" && <span className="wf-rond-tournant wf-rond-petit" aria-hidden="true" />}
              {e.nom || "—"} {e.faits}/{e.total}
            </span>
          </span>
        );
      })}
    </div>
  );
}

function LigneAgent({ agent, maintenant }: { agent: AgentWf; maintenant: number }) {
  const fin = agent.etat === "en_cours" ? maintenant : agent.finMs;
  const duree = agent.debutMs !== null && fin !== null && fin >= agent.debutMs ? fin - agent.debutMs : null;
  const info = [agent.modele, agent.outil, agent.apercu].filter(Boolean).join(" · ");
  return (
    <li className="wf-agent" data-etat={agent.etat} title={info || undefined}>
      <span className="wf-agent-icone" aria-hidden="true">
        {agent.etat === "en_cours" ? (
          <span className="wf-rond-tournant" />
        ) : agent.etat === "fait" ? (
          <svg width="12" height="12" viewBox="0 0 12 12">
            <path d="M2.5 6.2 L5 8.5 L9.5 3.5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        ) : (
          <svg width="12" height="12" viewBox="0 0 12 12">
            <path d="M3.5 3.5 L8.5 8.5 M8.5 3.5 L3.5 8.5" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
          </svg>
        )}
      </span>
      <span className="wf-agent-libelle">{agent.libelle}</span>
      <span className="wf-agent-apercu">
        {agent.outil && <span className="wf-agent-outil">{agent.outil} </span>}
        {agent.apercu ?? (agent.etat === "en_cours" ? "démarre…" : "")}
      </span>
      <span className="wf-agent-duree">{duree !== null ? dureeCourte(duree) : ""}</span>
      <span className="wf-sr">{libelleEtatAgent(agent)}</span>
    </li>
  );
}

function libelleEtatAgent(a: AgentWf): string {
  switch (a.etat) {
    case "fait":
      return "terminé";
    case "en_cours":
      return "en cours";
    case "interrompu":
      return "interrompu";
    case "echec":
      return "en échec";
  }
}

function Journal({ run }: { run: RunWf }) {
  if (run.journal.length === 0) return null;
  // Bilan : les `log()` du script, du premier au dernier ; on montre les derniers, récents
  // en tête. En cours : déjà les dernières fins d'agents, récentes en tête.
  const entrees = run.journal.some((e) => e.ms === null) ? [...run.journal].reverse() : run.journal;
  return (
    <section className="wf-journal" aria-label="Journal">
      <span className="wf-intertitre">Journal</span>
      <ul>
        {entrees.slice(0, 3).map((e, i) => (
          <li key={i} title={e.texte}>
            {e.ms !== null && <span className="wf-journal-heure">{heureCourte(e.ms)}</span>}
            {e.texte}
          </li>
        ))}
      </ul>
    </section>
  );
}
