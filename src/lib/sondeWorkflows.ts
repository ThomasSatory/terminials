import { useWorkspaceStore } from "../store/workspace";
import { useWorkflowsStore } from "../store/workflows";
import { chargerWorkflows, estVivant, type RunWf } from "./workflows";

/** Panneau ouvert : on suit de près. */
export const DELAI_PANNEAU_MS = 2000;
/** Panneau fermé, un workflow tourne : l'indicateur de la barre suit. */
export const DELAI_VIVANT_MS = 5000;
/** Rien ne tourne : on guette seulement un nouveau lancement. */
export const DELAI_REPOS_MS = 15000;

export function delaiSuivant(panneauOuvert: boolean, runs: RunWf[]): number {
  if (panneauOuvert) return DELAI_PANNEAU_MS;
  return runs.some(estVivant) ? DELAI_VIVANT_MS : DELAI_REPOS_MS;
}

/**
 * Sonde les workflows de l'espace actif (seul affiché, par le panneau et la barre du
 * haut). Relancée sur-le-champ à l'ouverture du panneau et au changement d'espace. Une
 * lecture en échec (Tauri absent, disque) est ignorée : la suivante réessaie.
 * Renvoie l'arrêt.
 */
export function demarrerSondeWorkflows(): () => void {
  let arrete = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let generation = 0;

  const tour = async () => {
    const g = ++generation;
    clearTimeout(timer);
    const s = useWorkspaceStore.getState();
    const ws = s.workspaces.find((w) => w.id === s.activeId);
    let runs: RunWf[] = [];
    if (ws) {
      try {
        runs = await chargerWorkflows(ws);
        // Une relance a eu lieu pendant la lecture : son résultat la remplace.
        if (g !== generation || arrete) return;
        useWorkflowsStore.getState().setRuns(ws.id, runs);
      } catch {
        // lecture suivante
      }
    }
    if (arrete || g !== generation) return;
    timer = setTimeout(tour, delaiSuivant(useWorkflowsStore.getState().panneauOuvert, runs));
  };

  const desWf = useWorkflowsStore.subscribe((s, p) => {
    if (s.panneauOuvert && !p.panneauOuvert) void tour();
  });
  const desWs = useWorkspaceStore.subscribe((s, p) => {
    if (s.activeId !== p.activeId) void tour();
  });
  void tour();
  return () => {
    arrete = true;
    clearTimeout(timer);
    desWf();
    desWs();
  };
}
