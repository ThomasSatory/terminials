//! Lecture du `meta` d'un script de workflow : `export const meta = { name, description,
//! phases: [{ title, detail, model }] }`. C'est un littéral JavaScript pur (clés sans
//! guillemets, chaînes entre apostrophes, virgules finales, commentaires), pas du JSON : un
//! petit analyseur le convertit en `serde_json::Value`. Tout ce qui n'est pas littéral
//! (variable, appel, gabarit `${…}`) fait échouer la lecture : le plan est alors inconnu.

use serde_json::{Map, Value};

/// Le plan déclaré par le script.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MetaScript {
    pub nom: Option<String>,
    pub description: Option<String>,
    pub phases: Vec<PhasePrevue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PhasePrevue {
    pub titre: String,
    pub detail: Option<String>,
    pub modele: Option<String>,
}

/// Lit le `meta` d'un script ; `None` s'il est absent ou n'est pas un littéral.
pub fn lire_meta(script: &str) -> Option<MetaScript> {
    let debut = script.find("export const meta")?;
    let reste = &script[debut + "export const meta".len()..];
    let egal = reste.find('=')?;
    let mut a = Analyseur {
        c: reste[egal + 1..].chars().collect(),
        i: 0,
    };
    let v = a.valeur()?;
    let o = v.as_object()?;
    let texte = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    let phases = o
        .get("phases")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter_map(|p| {
                    let p = p.as_object()?;
                    let t = |k: &str| p.get(k).and_then(Value::as_str).map(str::to_string);
                    Some(PhasePrevue {
                        titre: t("title")?,
                        detail: t("detail"),
                        modele: t("model"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(MetaScript {
        nom: texte("name"),
        description: texte("description"),
        phases,
    })
}

struct Analyseur {
    c: Vec<char>,
    i: usize,
}

impl Analyseur {
    fn voir(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    /// Saute blancs et commentaires.
    fn blancs(&mut self) {
        loop {
            match self.voir() {
                Some(ch) if ch.is_whitespace() => self.i += 1,
                Some('/') if self.c.get(self.i + 1) == Some(&'/') => {
                    while let Some(ch) = self.voir() {
                        self.i += 1;
                        if ch == '\n' {
                            break;
                        }
                    }
                }
                Some('/') if self.c.get(self.i + 1) == Some(&'*') => {
                    self.i += 2;
                    while self.i < self.c.len()
                        && !(self.c[self.i] == '*' && self.c.get(self.i + 1) == Some(&'/'))
                    {
                        self.i += 1;
                    }
                    self.i += 2;
                }
                _ => return,
            }
        }
    }

    fn valeur(&mut self) -> Option<Value> {
        self.blancs();
        match self.voir()? {
            '{' => self.objet(),
            '[' => self.tableau(),
            '\'' | '"' | '`' => self.chaine().map(Value::String),
            ch if ch == '-' || ch.is_ascii_digit() => self.nombre(),
            _ => match self.identifiant()?.as_str() {
                "true" => Some(Value::Bool(true)),
                "false" => Some(Value::Bool(false)),
                "null" => Some(Value::Null),
                _ => None,
            },
        }
    }

    fn objet(&mut self) -> Option<Value> {
        self.i += 1;
        let mut m = Map::new();
        loop {
            self.blancs();
            if self.voir()? == '}' {
                self.i += 1;
                return Some(Value::Object(m));
            }
            let cle = match self.voir()? {
                '\'' | '"' => self.chaine()?,
                _ => self.identifiant()?,
            };
            self.blancs();
            if self.voir()? != ':' {
                return None;
            }
            self.i += 1;
            let v = self.valeur()?;
            m.insert(cle, v);
            self.blancs();
            match self.voir()? {
                ',' => self.i += 1,
                '}' => {}
                _ => return None,
            }
        }
    }

    fn tableau(&mut self) -> Option<Value> {
        self.i += 1;
        let mut l = Vec::new();
        loop {
            self.blancs();
            if self.voir()? == ']' {
                self.i += 1;
                return Some(Value::Array(l));
            }
            l.push(self.valeur()?);
            self.blancs();
            match self.voir()? {
                ',' => self.i += 1,
                ']' => {}
                _ => return None,
            }
        }
    }

    fn chaine(&mut self) -> Option<String> {
        let q = self.voir()?;
        self.i += 1;
        let mut s = String::new();
        loop {
            let ch = self.voir()?;
            self.i += 1;
            match ch {
                c if c == q => return Some(s),
                '$' if q == '`' && self.voir() == Some('{') => return None,
                '\\' => {
                    let e = self.voir()?;
                    self.i += 1;
                    match e {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        'u' => {
                            let hex: String = self.c.get(self.i..self.i + 4)?.iter().collect();
                            self.i += 4;
                            s.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                        }
                        '\n' => {}
                        autre => s.push(autre),
                    }
                }
                autre => s.push(autre),
            }
        }
    }

    fn nombre(&mut self) -> Option<Value> {
        let debut = self.i;
        while matches!(self.voir(), Some(ch) if ch == '-' || ch == '.' || ch == '_' || ch.is_ascii_alphanumeric())
        {
            self.i += 1;
        }
        let t: String = self.c[debut..self.i]
            .iter()
            .filter(|&&c| c != '_')
            .collect();
        serde_json::from_str(&t).ok()
    }

    fn identifiant(&mut self) -> Option<String> {
        let debut = self.i;
        while matches!(self.voir(), Some(ch) if ch == '_' || ch == '$' || ch.is_alphanumeric()) {
            self.i += 1;
        }
        (self.i > debut).then(|| self.c[debut..self.i].iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = r#"
// en-tête
export const meta = {
  name: 'parametres-planning',
  description: "Paramètres du profil, rappel d'ordonnance",
  phases: [
    { title: 'Comprendre', detail: 'lecteurs Sonnet : profil, e2e', model: 'sonnet' },
    /* conception */
    { title: 'Concevoir', detail: `spec Opus + critique`, model: 'opus', },
    { title: 'Captures' },
  ],
}

const W = '/tmp/x'
"#;

    #[test]
    fn lit_le_plan_d_un_script() {
        let m = lire_meta(SCRIPT).unwrap();
        assert_eq!(m.nom.as_deref(), Some("parametres-planning"));
        assert_eq!(
            m.description.as_deref(),
            Some("Paramètres du profil, rappel d'ordonnance")
        );
        assert_eq!(m.phases.len(), 3);
        assert_eq!(m.phases[1].titre, "Concevoir");
        assert_eq!(m.phases[1].detail.as_deref(), Some("spec Opus + critique"));
        assert_eq!(m.phases[1].modele.as_deref(), Some("opus"));
        assert_eq!(m.phases[2].detail, None);
    }

    #[test]
    fn echappements_et_nombres() {
        let m = lire_meta(
            r#"export const meta = { name: 'l\'outil', x: -1.5, y: [true, null], phases: [] }"#,
        )
        .unwrap();
        assert_eq!(m.nom.as_deref(), Some("l'outil"));
        assert!(m.phases.is_empty());
    }

    #[test]
    fn refuse_ce_qui_n_est_pas_litteral() {
        assert_eq!(lire_meta("export const meta = { name: NOM }"), None);
        assert_eq!(lire_meta("export const meta = { name: `a${b}` }"), None);
        assert_eq!(lire_meta("const x = 1"), None);
    }
}
