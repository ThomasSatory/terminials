import { invoke } from "@tauri-apps/api/core";

/** Copie un texte dans le presse-papier du système (CLIPBOARD et PRIMARY sous Linux) par
    le Rust : navigator.clipboard.writeText est refusé ou perdu par WebKitGTK hors d'un
    geste utilisateur. Repli sur l'API de la page si la commande échoue. */
export function copierTexte(texte: string): void {
  if (!texte) return;
  invoke("copier_presse_papier", { texte }).catch(() => {
    void navigator.clipboard?.writeText(texte).catch(() => {});
  });
}
