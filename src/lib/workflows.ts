import { invoke } from "@tauri-apps/api/core";
import type { Workspace } from "../store/workspace";

/** Workflows Claude Code d'un espace, tels que `workflows_espace` les lit sur disque
    (crates/core/src/workflows). */

export type StatutRun = "en_cours" | "inactif" | "termine" | "interrompu" | "echec";
export type EtatPhase = "fait" | "en_cours" | "a_venir" | "non_jouee";
export type EtatAgent = "fait" | "en_cours" | "interrompu" | "echec";

export interface AgentWf {
  id: string;
  libelle: string;
  modele: string | null;
  etat: EtatAgent;
  debutMs: number | null;
  finMs: number | null;
  /** Dernier outil appelé (agent en cours). */
  outil: string | null;
  /** Argument du dernier outil (en cours) ou début du compte rendu (fini). */
  apercu: string | null;
}

export interface EtapeWf {
  nom: string;
  faits: number;
  actifs: number;
  total: number;
}

export interface PhaseWf {
  titre: string;
  detail: string | null;
  modele: string | null;
  etat: EtatPhase;
  debutMs: number | null;
  finMs: number | null;
  etapes: EtapeWf[];
  agents: AgentWf[];
}

export interface EntreeJournalWf {
  ms: number | null;
  texte: string;
}

export interface RunWf {
  runId: string;
  sessionId: string;
  nom: string;
  description: string | null;
  statut: StatutRun;
  debutMs: number | null;
  finMs: number | null;
  derniereActiviteMs: number | null;
  phases: PhaseWf[];
  nbAgents: number;
  nbActifs: number;
  tokens: number | null;
  journal: EntreeJournalWf[];
  script: string | null;
}

/** Dossiers et sessions Claude à fouiller pour un espace : son dossier, et la session de
    chacun de ses onglets (hook SessionStart). */
export function sourcesEspace(ws: Pick<Workspace, "cwd" | "tabs">): {
  cwds: string[];
  sessions: { id: string; cwd: string }[];
} {
  const sessions = ws.tabs.flatMap((t) => (t.claude ? [{ id: t.claude.id, cwd: t.claude.cwd }] : []));
  const cwds = [...new Set([ws.cwd, ...ws.tabs.flatMap((t) => (t.cwd ? [t.cwd] : []))].filter(Boolean))];
  return { cwds, sessions };
}

export function chargerWorkflows(ws: Pick<Workspace, "cwd" | "tabs">): Promise<RunWf[]> {
  return invoke<RunWf[]>("workflows_espace", sourcesEspace(ws));
}

/** « 45 s », « 4 min », « 2 h 37 », « 3 j 4 h ». */
export function dureeCourte(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  if (s < 60) return `${s} s`;
  const min = Math.round(s / 60);
  if (min < 60) return `${min} min`;
  const h = Math.floor(min / 60);
  if (h < 24) return `${h} h ${String(min % 60).padStart(2, "0")}`;
  return `${Math.floor(h / 24)} j ${h % 24} h`;
}

/** « 19:13 » (heure locale). */
export function heureCourte(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** « 5,6 M », « 820 k », « 950 ». */
export function nombreCourt(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1).replace(".", ",")} M`;
  if (n >= 1_000) return `${Math.round(n / 1_000)} k`;
  return String(n);
}

/** Exécution vivante : on la suit de près (sondage rapproché, indicateur qui tourne). */
export function estVivant(r: RunWf): boolean {
  return r.statut === "en_cours";
}

/** Phase affichée ouverte par défaut : celle en cours, sinon la dernière jouée. */
export function phaseCourante(r: RunWf): number {
  const enCours = r.phases.findIndex((p) => p.etat === "en_cours");
  if (enCours >= 0) return enCours;
  for (let i = r.phases.length - 1; i >= 0; i--) if (r.phases[i].agents.length > 0) return i;
  return -1;
}

/** Avancement d'une phase, de 0 à 1 : faite = 1 ; en cours = part de ses agents rendus. */
export function avancementPhase(p: PhaseWf): number {
  if (p.etat === "fait") return 1;
  if (p.etat !== "en_cours" || p.agents.length === 0) return 0;
  return p.agents.filter((a) => a.etat === "fait").length / p.agents.length;
}

/** Durée d'une phase : de son premier agent à son dernier rendu (ou à maintenant). */
export function dureePhase(p: PhaseWf, maintenant: number): number | null {
  if (p.debutMs === null) return null;
  if (p.etat === "en_cours") return maintenant - p.debutMs;
  const fin = p.finMs ?? Math.max(...p.agents.map((a) => a.finMs ?? 0));
  return fin > p.debutMs ? fin - p.debutMs : null;
}

/** Durée totale : bilan, sinon depuis le premier agent. */
export function dureeRun(r: RunWf, maintenant: number): number | null {
  if (r.debutMs === null) return null;
  const fin = r.finMs ?? (r.statut === "en_cours" ? maintenant : r.derniereActiviteMs);
  return fin !== null && fin >= r.debutMs ? fin - r.debutMs : null;
}

/** Modèles d'une phase : celui du plan, sinon ceux de ses agents (« Sonnet + Opus »). */
export function modelesPhase(p: PhaseWf): string | null {
  if (p.modele) return p.modele;
  const m = [...new Set(p.agents.flatMap((a) => (a.modele ? [a.modele] : [])))];
  return m.length > 0 ? m.join(" + ") : null;
}

/** Agents d'une phase dans l'ordre de lecture : en cours d'abord, puis les derniers rendus
    (plus récents en tête), le reste ensuite. `max` premiers, et combien restent cachés. */
export function agentsALister(p: PhaseWf, max: number): { visibles: AgentWf[]; caches: number } {
  const rang = (a: AgentWf) => (a.etat === "en_cours" ? 0 : 1);
  const tries = [...p.agents].sort(
    (a, b) => rang(a) - rang(b) || (b.finMs ?? b.debutMs ?? 0) - (a.finMs ?? a.debutMs ?? 0),
  );
  return { visibles: tries.slice(0, max), caches: Math.max(0, tries.length - max) };
}

export function libelleStatut(r: RunWf, maintenant: number): string {
  switch (r.statut) {
    case "en_cours":
      return "En cours";
    case "inactif":
      return r.derniereActiviteMs !== null
        ? `Sans nouvelles depuis ${dureeCourte(maintenant - r.derniereActiviteMs)}`
        : "Sans nouvelles";
    case "termine":
      return "Terminé";
    case "interrompu":
      return "Interrompu";
    case "echec":
      return "Échec";
  }
}
