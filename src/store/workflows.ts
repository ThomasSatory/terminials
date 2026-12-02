import { create } from "zustand";
import type { RunWf } from "../lib/workflows";

/**
 * Panneau Workflow : ouvert ou non (un seul réglage pour toute l'app, le contenu suit
 * l'espace actif), dernière lecture des workflows de chaque espace, exécution choisie.
 * Jamais persisté.
 */
interface WorkflowsState {
  panneauOuvert: boolean;
  /** Dernière lecture par espace ; absent : pas encore lu. */
  runs: Record<string, RunWf[]>;
  /** Exécution affichée par espace ; absente (ou disparue) : la première de la liste. */
  choix: Record<string, string>;
  basculerPanneau: () => void;
  fermerPanneau: () => void;
  setRuns: (wsId: string, runs: RunWf[]) => void;
  choisir: (wsId: string, runId: string) => void;
  oublierEspace: (wsId: string) => void;
}

export const useWorkflowsStore = create<WorkflowsState>((set) => ({
  panneauOuvert: false,
  runs: {},
  choix: {},
  basculerPanneau: () => set((s) => ({ panneauOuvert: !s.panneauOuvert })),
  fermerPanneau: () => set((s) => (s.panneauOuvert ? { panneauOuvert: false } : s)),
  // Lecture identique à la précédente (cas courant au sondage) : aucun rendu.
  setRuns: (wsId, runs) =>
    set((s) => (JSON.stringify(s.runs[wsId]) === JSON.stringify(runs) ? s : { runs: { ...s.runs, [wsId]: runs } })),
  choisir: (wsId, runId) => set((s) => ({ choix: { ...s.choix, [wsId]: runId } })),
  oublierEspace: (wsId) =>
    set((s) => {
      if (!(wsId in s.runs) && !(wsId in s.choix)) return s;
      const { [wsId]: _r, ...runs } = s.runs;
      const { [wsId]: _c, ...choix } = s.choix;
      return { runs, choix };
    }),
}));

/** Exécution affichée pour un espace. */
export function runAffiche(runs: RunWf[] | undefined, choix: string | undefined): RunWf | null {
  if (!runs || runs.length === 0) return null;
  return runs.find((r) => r.runId === choix) ?? runs[0];
}
