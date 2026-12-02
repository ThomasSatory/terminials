import { describe, expect, it } from "vitest";
import {
  agentsALister,
  avancementPhase,
  dureeCourte,
  dureePhase,
  libelleStatut,
  modelesPhase,
  nombreCourt,
  phaseCourante,
  sourcesEspace,
  type AgentWf,
  type PhaseWf,
  type RunWf,
} from "./workflows";
import { delaiSuivant, DELAI_PANNEAU_MS, DELAI_REPOS_MS, DELAI_VIVANT_MS } from "./sondeWorkflows";
import { runAffiche } from "../store/workflows";

const agent = (id: string, etat: AgentWf["etat"], debutMs: number, finMs: number | null = null): AgentWf => ({
  id,
  libelle: id,
  modele: "Sonnet",
  etat,
  debutMs,
  finMs,
  outil: null,
  apercu: null,
});

const phase = (titre: string, etat: PhaseWf["etat"], agents: AgentWf[] = []): PhaseWf => ({
  titre,
  detail: null,
  modele: null,
  etat,
  debutMs: agents.length ? Math.min(...agents.map((a) => a.debutMs ?? 0)) : null,
  finMs: null,
  etapes: [],
  agents,
});

const run = (phases: PhaseWf[], statut: RunWf["statut"] = "en_cours"): RunWf => ({
  runId: "wf_1",
  sessionId: "s",
  nom: "revue",
  description: null,
  statut,
  debutMs: 0,
  finMs: null,
  derniereActiviteMs: 1000,
  phases,
  nbAgents: 0,
  nbActifs: 0,
  tokens: null,
  journal: [],
  script: null,
});

describe("workflows", () => {
  it("formate les durées et les nombres", () => {
    expect(dureeCourte(45_000)).toBe("45 s");
    expect(dureeCourte(4 * 60_000)).toBe("4 min");
    expect(dureeCourte((2 * 60 + 37) * 60_000)).toBe("2 h 37");
    expect(dureeCourte((2 * 60 + 5) * 60_000)).toBe("2 h 05");
    expect(dureeCourte(27 * 3_600_000)).toBe("1 j 3 h");
    expect(nombreCourt(5_612_345)).toBe("5,6 M");
    expect(nombreCourt(820_400)).toBe("820 k");
    expect(nombreCourt(950)).toBe("950");
  });

  it("ouvre la phase en cours, sinon la dernière jouée", () => {
    const fait = phase("A", "fait", [agent("a", "fait", 0, 10)]);
    expect(phaseCourante(run([fait, phase("B", "en_cours", [agent("b", "en_cours", 20)]), phase("C", "a_venir")]))).toBe(1);
    expect(phaseCourante(run([fait, phase("C", "non_jouee")], "interrompu"))).toBe(0);
    expect(phaseCourante(run([phase("C", "a_venir")]))).toBe(-1);
  });

  it("mesure l'avancement et la durée d'une phase", () => {
    const p = phase("B", "en_cours", [agent("a", "fait", 100, 200), agent("b", "en_cours", 150), agent("c", "en_cours", 160), agent("d", "fait", 100, 300)]);
    expect(avancementPhase(p)).toBe(0.5);
    expect(avancementPhase(phase("A", "fait"))).toBe(1);
    expect(avancementPhase(phase("C", "a_venir"))).toBe(0);
    expect(dureePhase(p, 1_000)).toBe(900);
    expect(dureePhase(phase("A", "fait", [agent("a", "fait", 100, 400)]), 1_000)).toBe(300);
  });

  it("liste les agents en cours d'abord, puis les derniers rendus", () => {
    const p = phase("B", "en_cours", [agent("vieux", "fait", 0, 10), agent("actif", "en_cours", 5), agent("recent", "fait", 0, 50)]);
    const { visibles, caches } = agentsALister(p, 2);
    expect(visibles.map((a) => a.id)).toEqual(["actif", "recent"]);
    expect(caches).toBe(1);
  });

  it("nomme les modèles d'une phase sans plan", () => {
    const p = phase("B", "fait", [agent("a", "fait", 0), { ...agent("b", "fait", 0), modele: "Opus" }]);
    expect(modelesPhase(p)).toBe("Sonnet + Opus");
    expect(modelesPhase({ ...p, modele: "Haiku" })).toBe("Haiku");
  });

  it("dit depuis quand une exécution est sans nouvelles", () => {
    expect(libelleStatut({ ...run([]), statut: "inactif", derniereActiviteMs: 0 }, 25 * 60_000)).toBe(
      "Sans nouvelles depuis 25 min",
    );
    expect(libelleStatut(run([], "termine"), 0)).toBe("Terminé");
  });

  it("cherche dans le dossier de l'espace et les sessions de ses onglets", () => {
    const src = sourcesEspace({
      cwd: "/p",
      tabs: [
        { id: "t1", claude: { id: "s1", cwd: "/p/sous" } },
        { id: "t2", cwd: "/p" },
      ],
    });
    expect(src).toEqual({ cwds: ["/p"], sessions: [{ id: "s1", cwd: "/p/sous" }] });
  });

  it("sonde de près quand le panneau est ouvert ou qu'un workflow tourne", () => {
    expect(delaiSuivant(true, [])).toBe(DELAI_PANNEAU_MS);
    expect(delaiSuivant(false, [run([])])).toBe(DELAI_VIVANT_MS);
    expect(delaiSuivant(false, [run([], "termine")])).toBe(DELAI_REPOS_MS);
  });

  it("affiche l'exécution choisie, sinon la première", () => {
    const a = { ...run([]), runId: "a" };
    const b = { ...run([]), runId: "b" };
    expect(runAffiche([a, b], "b")).toBe(b);
    expect(runAffiche([a, b], "disparue")).toBe(a);
    expect(runAffiche([], undefined)).toBeNull();
  });
});
