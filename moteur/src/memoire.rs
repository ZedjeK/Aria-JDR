//! La mémoire de la campagne : ce que le MJ doit retenir, d'un échange et d'une session à l'autre.
//!
//! Trois fichiers Markdown dans le dossier de la campagne, lisibles et modifiables à la main :
//! - `souvenirs.md` : le journal, dans l'ordre (combats et scènes terminés) ;
//! - `pnj.md` : les PNJ rencontrés, leur rôle, leur attitude envers le personnage, leur état ;
//! - `fils.md` : les fils de l'histoire (quêtes, promesses, dettes, menaces), ouverts puis clos.
//!
//! Le MJ écrit par ses outils ; le moteur valide, puis réécrit les fichiers. L'état d'un PNJ (vivant ou mort),
//! lui, ne vient que du moteur. À chaque requête, le MJ reçoit le bloc Mémoire : les fils ouverts, les PNJ
//! connus, les souvenirs récents en entier et les plus vieux réduits à leur titre, dans une taille bornée.

use std::fs;
use std::io;
use std::path::Path;

use indexmap::IndexMap;
use thiserror::Error;

use crate::campagne::{Campagne, blancs_resserres, ecrire_atomique, lignes_python, lire_texte, strip_python};

/// Les caractères du bloc Mémoire, environ 1 500 jetons.
pub const BLOC_MAX: i64 = 5000;
/// La longueur maximale de chaque champ écrit par le MJ.
pub const LONGUEURS: [(&str, usize); 6] = [
    ("nom", 40),
    ("rôle", 120),
    ("attitude", 160),
    ("fil", 200),
    ("issue", 200),
    ("titre", 60),
];
pub const VIVANT: &str = "vivant";
pub const MORT: &str = "mort";
const IDENTIFIANT_MAX: usize = 40;

/// Une écriture refusée par le moteur. Le message est renvoyé tel quel au MJ.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct MemoireRefusee(pub String);

/// Un PNJ que le personnage a rencontré.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PnjConnu {
    pub nom: String,
    pub role: String,
    pub attitude: String,
    pub etat: String,
}

/// Un fil de l'histoire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fil {
    pub texte: String,
    /// `None` tant que le fil est ouvert.
    pub issue: Option<String>,
}

impl Fil {
    /// Vrai tant que le fil n'a pas d'issue.
    pub fn ouvert(&self) -> bool {
        self.issue.is_none()
    }
}

/// Une section « ## titre » d'un fichier, avec ses champs « - Clé : valeur » (clés en minuscules).
type Section<'a> = (&'a str, IndexMap<String, &'a str>);

/// Les sections « ## titre » d'un fichier, avec leurs champs « - Clé : valeur ».
fn sections(texte: &str) -> Vec<Section<'_>> {
    let mut sections: Vec<Section<'_>> = Vec::new();
    for ligne in lignes_python(texte) {
        if let Some(titre) = ligne.strip_prefix("## ") {
            sections.push((strip_python(titre), IndexMap::new()));
        } else if let Some((_, champs)) = sections.last_mut()
            && let Some((cle, valeur)) = champ(strip_python(ligne))
        {
            champs.insert(strip_python(cle).to_lowercase(), strip_python(valeur));
        }
    }
    sections
}

/// Un champ « - Clé : valeur », comme `^- ([^:]+?) : (.*)$` : la clé s'arrête au premier « : », qui doit être
/// entouré d'espaces.
fn champ(ligne: &str) -> Option<(&str, &str)> {
    let reste = ligne.strip_prefix("- ")?;
    let deux_points = reste.find(':')?;
    let cle = reste.get(..deux_points.checked_sub(1)?)?;
    let valide = !cle.is_empty()
        && reste.get(deux_points - 1..deux_points) == Some(" ")
        && reste.get(deux_points + 1..deux_points + 2) == Some(" ");
    valide.then(|| (cle, reste.get(deux_points + 2..).unwrap_or_default()))
}

/// Le titre d'un PNJ, « Nom (identifiant) », comme `^(.+) \(([a-z0-9_]+)\)$`.
fn titre_pnj(titre: &str) -> Option<(&str, &str)> {
    let sans_fin = titre.strip_suffix(')')?;
    let (nom, identifiant) = sans_fin.rsplit_once(" (")?;
    let valide = !nom.is_empty()
        && !nom.contains('\n')
        && !identifiant.is_empty()
        && identifiant
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    valide.then_some((nom, identifiant))
}

/// Un identifiant valide : minuscules, chiffres et `_`, 40 caractères au plus.
fn identifiant_valide(identifiant: &str) -> bool {
    (1..=IDENTIFIANT_MAX).contains(&identifiant.len())
        && identifiant
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Les souvenirs d'un journal : chacun commence par son titre « ## … » en début de ligne.
fn souvenirs(texte: &str) -> Vec<String> {
    let mut coupures = vec![0];
    coupures.extend(
        texte
            .match_indices('\n')
            .map(|(i, _)| i + 1)
            .filter(|&i| texte.get(i..).is_some_and(|suite| suite.starts_with("## "))),
    );
    coupures.push(texte.len());
    coupures
        .windows(2)
        .filter_map(|bornes| texte.get(*bornes.first()?..*bornes.last()?))
        .filter(|morceau| morceau.starts_with("## "))
        .map(|morceau| strip_python(morceau).to_string())
        .collect()
}

fn verifier(champ: &str, valeur: &str) -> Result<String, MemoireRefusee> {
    let valeur = blancs_resserres(valeur);
    if valeur.is_empty() {
        return Err(MemoireRefusee(format!("« {champ} » ne peut pas être vide.")));
    }
    let maximum = LONGUEURS
        .iter()
        .find(|(nom, _)| *nom == champ)
        .map_or(usize::MAX, |(_, max)| *max);
    let longueur = valeur.chars().count();
    if longueur > maximum {
        return Err(MemoireRefusee(format!(
            "« {champ} » est trop long ({longueur} caractères, {maximum} au plus)."
        )));
    }
    Ok(valeur)
}

/// Vérifie un identifiant écrit par le MJ (minuscules, chiffres et `_`).
pub fn verifier_identifiant(identifiant: &str) -> Result<&str, MemoireRefusee> {
    if identifiant_valide(identifiant) {
        Ok(identifiant)
    } else {
        Err(MemoireRefusee(format!(
            "Identifiant invalide : « {identifiant} ». Minuscules, chiffres et _ seulement, par exemple doc_mori."
        )))
    }
}

/// Écrit un fichier entier sans jamais laisser une version à moitié écrite.
fn ecrire(chemin: &Path, texte: &str) -> Result<(), MemoireRefusee> {
    let resultat = match chemin.parent() {
        Some(parent) => fs::create_dir_all(parent).and_then(|()| ecrire_atomique(chemin, texte)),
        None => ecrire_atomique(chemin, texte),
    };
    resultat.map_err(|erreur| {
        MemoireRefusee(format!(
            "La mémoire n'a pas pu être écrite ({erreur}) : rien n'a changé."
        ))
    })
}

/// La mémoire d'une campagne.
#[derive(Debug, Clone, Default)]
pub struct Memoire {
    /// `None` (le banc d'essai) : elle ne vit qu'en mémoire vive.
    pub campagne: Option<Campagne>,
    pub pnj: IndexMap<String, PnjConnu>,
    pub fils: IndexMap<String, Fil>,
    pub souvenirs: Vec<String>,
}

impl Memoire {
    /// Relit la mémoire de la campagne. Sans campagne (le banc d'essai), elle ne vit qu'en mémoire vive.
    pub fn new(campagne: Option<Campagne>) -> io::Result<Self> {
        let mut memoire = Self::default();
        let Some(campagne) = campagne else {
            return Ok(memoire);
        };
        if campagne.pnj().is_file() {
            let texte = lire_texte(&campagne.pnj())?;
            for (titre, champs) in sections(&texte) {
                if let Some((nom, identifiant)) = titre_pnj(titre)
                    && let (Some(role), Some(attitude)) = (champs.get("rôle"), champs.get("attitude"))
                {
                    let etat = champs.get("état").copied().unwrap_or(VIVANT);
                    memoire.pnj.insert(
                        identifiant.to_string(),
                        PnjConnu {
                            nom: nom.to_string(),
                            role: role.to_string(),
                            attitude: attitude.to_string(),
                            etat: etat.to_string(),
                        },
                    );
                }
            }
        }
        if campagne.fils().is_file() {
            let texte = lire_texte(&campagne.fils())?;
            for (titre, champs) in sections(&texte) {
                if identifiant_valide(titre)
                    && let Some(fil) = champs.get("fil")
                {
                    let issue = champs.get("issue").map(|i| i.to_string());
                    memoire.fils.insert(
                        titre.to_string(),
                        Fil {
                            texte: fil.to_string(),
                            issue,
                        },
                    );
                }
            }
        }
        if campagne.souvenirs().is_file() {
            memoire.souvenirs = souvenirs(&lire_texte(&campagne.souvenirs())?);
        }
        memoire.campagne = Some(campagne);
        Ok(memoire)
    }

    // --- Écritures (le MJ par ses outils, le moteur pour les états) ---

    /// Un PNJ rencontré, ou son attitude qui change. Son état reste celui que le moteur connaît.
    pub fn noter_pnj(
        &mut self,
        identifiant: &str,
        nom: &str,
        role: &str,
        attitude: &str,
    ) -> Result<PnjConnu, MemoireRefusee> {
        verifier_identifiant(identifiant)?;
        let etat = self
            .pnj
            .get(identifiant)
            .map_or(VIVANT, |ancien| ancien.etat.as_str())
            .to_string();
        let pnj = PnjConnu {
            nom: verifier("nom", nom)?,
            role: verifier("rôle", role)?,
            attitude: verifier("attitude", attitude)?,
            etat,
        };
        let mut tous = self.pnj.clone();
        tous.insert(identifiant.to_string(), pnj.clone());
        self.ecrire_pnj(tous)?;
        Ok(pnj)
    }

    /// Change l'état d'un PNJ connu (vivant, mort) ; sans effet sur un PNJ inconnu.
    pub fn marquer_etat(&mut self, identifiant: &str, etat: &str) -> Result<(), MemoireRefusee> {
        match self.pnj.get(identifiant) {
            Some(pnj) if pnj.etat != etat => {
                let mut tous = self.pnj.clone();
                if let Some(pnj) = tous.get_mut(identifiant) {
                    pnj.etat = etat.to_string();
                }
                self.ecrire_pnj(tous)
            }
            _ => Ok(()),
        }
    }

    /// Vrai si le moteur sait ce PNJ mort.
    pub fn est_mort(&self, identifiant: &str) -> bool {
        self.pnj.get(identifiant).is_some_and(|p| p.etat == MORT)
    }

    /// Ouvre un nouveau fil de l'histoire.
    pub fn ouvrir_fil(&mut self, identifiant: &str, texte: &str) -> Result<Fil, MemoireRefusee> {
        verifier_identifiant(identifiant)?;
        if let Some(fil) = self.fils.get(identifiant) {
            let etat = if fil.ouvert() { "ouvert" } else { "clos" };
            return Err(MemoireRefusee(format!(
                "Le fil « {identifiant} » existe déjà ({etat}) : prends un autre identifiant."
            )));
        }
        let fil = Fil {
            texte: verifier("fil", texte)?,
            issue: None,
        };
        let mut tous = self.fils.clone();
        tous.insert(identifiant.to_string(), fil.clone());
        self.ecrire_fils(tous)?;
        Ok(fil)
    }

    /// Clôt un fil ouvert, avec son issue.
    pub fn clore_fil(&mut self, identifiant: &str, issue: &str) -> Result<Fil, MemoireRefusee> {
        let Some(ancien) = self.fils.get(identifiant) else {
            let mut ouverts: Vec<&str> = self
                .fils
                .iter()
                .filter(|(_, f)| f.ouvert())
                .map(|(i, _)| i.as_str())
                .collect();
            ouverts.sort_unstable();
            // Comme la liste de Python, entre crochets, ou « aucun ».
            let liste = if ouverts.is_empty() {
                "aucun".to_string()
            } else {
                format!(
                    "[{}]",
                    ouverts
                        .iter()
                        .map(|i| format!("'{i}'"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            return Err(MemoireRefusee(format!(
                "Fil inconnu : « {identifiant} ». Fils ouverts : {liste}."
            )));
        };
        if !ancien.ouvert() {
            return Err(MemoireRefusee(format!("Le fil « {identifiant} » est déjà clos.")));
        }
        let fil = Fil {
            texte: ancien.texte.clone(),
            issue: Some(verifier("issue", issue)?),
        };
        let mut tous = self.fils.clone();
        tous.insert(identifiant.to_string(), fil.clone());
        self.ecrire_fils(tous)?;
        Ok(fil)
    }

    /// Ajoute un souvenir au journal. Renvoie l'erreur si l'écriture échoue.
    pub fn ajouter_souvenir(&mut self, souvenir: &str) -> io::Result<()> {
        if let Some(campagne) = &self.campagne {
            campagne.ajouter_souvenir(souvenir)?;
        }
        self.souvenirs.push(strip_python(souvenir).to_string());
        Ok(())
    }

    fn ecrire_pnj(&mut self, pnj: IndexMap<String, PnjConnu>) -> Result<(), MemoireRefusee> {
        if let Some(campagne) = &self.campagne {
            let sections: Vec<String> = pnj
                .iter()
                .map(|(i, p)| {
                    format!(
                        "## {} ({i})\n- Rôle : {}\n- Attitude : {}\n- État : {}\n",
                        p.nom, p.role, p.attitude, p.etat
                    )
                })
                .collect();
            ecrire(
                &campagne.pnj(),
                &format!("# PNJ de la campagne\n\n{}", sections.join("\n")),
            )?;
        }
        self.pnj = pnj;
        Ok(())
    }

    fn ecrire_fils(&mut self, fils: IndexMap<String, Fil>) -> Result<(), MemoireRefusee> {
        if let Some(campagne) = &self.campagne {
            let sections: Vec<String> = fils
                .iter()
                .map(|(i, f)| {
                    let issue = match f.issue.as_deref() {
                        Some(issue) if !issue.is_empty() => format!("- Issue : {issue}\n"),
                        _ => String::new(),
                    };
                    format!("## {i}\n- Fil : {}\n{issue}", f.texte)
                })
                .collect();
            ecrire(
                &campagne.fils(),
                &format!("# Fils de la campagne\n\n{}", sections.join("\n")),
            )?;
        }
        self.fils = fils;
        Ok(())
    }

    // --- Ce que le MJ lit ---

    /// Le résumé de la mémoire que reçoit le MJ ; vide tant que la campagne n'a rien retenu. Les fils ouverts
    /// et les PNJ passent toujours ; les souvenirs remplissent la place qui reste (`limite` caractères en tout,
    /// [`BLOC_MAX`] d'ordinaire), les plus récents en entier, les autres par leur titre.
    pub fn bloc(&self, limite: i64) -> String {
        let mut parties: Vec<String> = Vec::new();
        let ouverts: Vec<String> = self
            .fils
            .iter()
            .filter(|(_, f)| f.ouvert())
            .map(|(i, f)| format!("- {i} : {}", f.texte))
            .collect();
        if !ouverts.is_empty() {
            parties.push(format!("### Fils ouverts\n{}", ouverts.join("\n")));
        }
        if !self.pnj.is_empty() {
            let lignes: Vec<String> = self
                .pnj
                .iter()
                .map(|(i, p)| {
                    let etat = if p.etat == VIVANT {
                        String::new()
                    } else {
                        format!(" [{}]", p.etat)
                    };
                    format!("- {} ({i}) — {} — attitude : {}{etat}", p.nom, p.role, p.attitude)
                })
                .collect();
            parties.push(format!("### PNJ connus\n{}", lignes.join("\n")));
        }
        if !self.souvenirs.is_empty() {
            let prise: i64 = parties.iter().map(|p| longueur(p) + 2).sum();
            parties.push(self.bloc_souvenirs(limite - prise));
        }
        parties.join("\n\n")
    }

    fn bloc_souvenirs(&self, mut place: i64) -> String {
        let entete = "### Souvenirs (du plus ancien au plus récent)\n";
        place -= longueur(entete);
        let mut entiers: Vec<String> = Vec::new();
        let mut titres: Vec<String> = Vec::new();
        for souvenir in self.souvenirs.iter().rev() {
            let texte = format!("##{souvenir}"); // « ## » devient « #### » : un niveau sous la section
            if titres.is_empty() && longueur(&texte) + 2 <= place {
                place -= longueur(&texte) + 2;
                entiers.insert(0, texte);
            } else {
                let premiere = lignes_python(souvenir).first().copied().unwrap_or_default();
                titres.insert(0, format!("- {}", premiere.chars().skip(3).collect::<String>()));
            }
        }
        let note = |n: usize| -> Vec<String> {
            if n == 0 {
                Vec::new()
            } else {
                vec![format!("- ({n} souvenirs plus anciens, dans souvenirs.md)")]
            }
        };
        let mut oublies = 0;
        while !titres.is_empty() {
            let pris: i64 = note(oublies).iter().chain(&titres).map(|t| longueur(t) + 1).sum();
            if pris < place {
                break;
            }
            titres.remove(0);
            oublies += 1;
        }
        let mut lignes = note(oublies);
        lignes.append(&mut titres);
        if !lignes.is_empty() && !entiers.is_empty() {
            lignes.push(String::new());
        }
        lignes.push(entiers.join("\n\n"));
        format!("{entete}{}", strip_python(&lignes.join("\n")))
    }
}

/// La longueur d'un texte comme la compte Python : en caractères.
fn longueur(texte: &str) -> i64 {
    i64::try_from(texte.chars().count()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::campagne::essai::DossierTemporaire;
    use crate::campagne::{ecrire_texte, texte_pour_le_disque};

    fn memoire_de(dossier: &Path) -> Memoire {
        Memoire::new(Some(Campagne::new(dossier))).unwrap()
    }

    #[test]
    fn les_pnj_survivent_a_la_relecture() {
        let dossier = DossierTemporaire::new();
        let mut memoire = memoire_de(dossier.chemin());
        memoire
            .noter_pnj("doc_mori", "Doc Mori", "charcudoc du quartier", "méfiant")
            .unwrap();
        memoire
            .noter_pnj(
                "doc_mori",
                "Doc Mori",
                "charcudoc du quartier",
                "amical, il doit un service à Kaito",
            )
            .unwrap();
        memoire.marquer_etat("doc_mori", MORT).unwrap();
        let texte = lire_texte(&dossier.chemin().join("pnj.md")).unwrap();
        assert!(texte.contains("## Doc Mori (doc_mori)") && texte.contains("- État : mort"));
        let relue = memoire_de(dossier.chemin());
        assert_eq!(
            relue.pnj["doc_mori"].attitude,
            "amical, il doit un service à Kaito"
        );
        assert!(relue.est_mort("doc_mori"));
    }

    #[test]
    fn noter_un_pnj_ne_le_ressuscite_pas() {
        let mut memoire = Memoire::default();
        memoire.noter_pnj("ganger", "Ganger", "voyou", "hostile").unwrap();
        memoire.marquer_etat("ganger", MORT).unwrap();
        memoire.noter_pnj("ganger", "Ganger", "voyou", "repenti").unwrap();
        assert!(memoire.est_mort("ganger"));
    }

    #[test]
    fn les_fils_s_ouvrent_et_se_closent() {
        let dossier = DossierTemporaire::new();
        let mut memoire = memoire_de(dossier.chemin());
        memoire
            .ouvrir_fil("dette_mori", "Doc Mori doit un service à Kaito.")
            .unwrap();
        assert!(
            memoire
                .ouvrir_fil("dette_mori", "Encore.")
                .unwrap_err()
                .0
                .contains("existe déjà")
        );
        let erreur = memoire.clore_fil("colis", "Livré.").unwrap_err().0;
        assert_eq!(erreur, "Fil inconnu : « colis ». Fils ouverts : ['dette_mori'].");
        memoire
            .clore_fil("dette_mori", "Mori a recousu Kaito gratuitement.")
            .unwrap();
        assert!(
            memoire
                .clore_fil("dette_mori", "Encore.")
                .unwrap_err()
                .0
                .contains("déjà clos")
        );
        assert!(
            memoire
                .clore_fil("x", "Encore.")
                .unwrap_err()
                .0
                .ends_with("Fils ouverts : aucun.")
        );
        let relue = memoire_de(dossier.chemin());
        assert_eq!(
            relue.fils["dette_mori"].issue.as_deref(),
            Some("Mori a recousu Kaito gratuitement.")
        );
    }

    #[test]
    fn le_moteur_valide_ce_que_le_mj_ecrit() {
        let mut memoire = Memoire::default();
        let erreur = memoire
            .noter_pnj("Doc Mori", "Doc Mori", "charcudoc", "amical")
            .unwrap_err()
            .0;
        assert!(erreur.contains("Identifiant invalide"));
        assert!(memoire.ouvrir_fil("colis", "   ").unwrap_err().0.contains("vide"));
        let erreur = memoire
            .noter_pnj("mori", "Mori", &"charcudoc ".repeat(30), "amical")
            .unwrap_err()
            .0;
        assert_eq!(erreur, "« rôle » est trop long (299 caractères, 120 au plus).");
        assert!(memoire.pnj.is_empty() && memoire.fils.is_empty());
    }

    #[test]
    fn un_disque_plein_ne_change_rien() {
        let dossier = DossierTemporaire::new();
        let mut memoire = memoire_de(dossier.chemin());
        // Le fichier temporaire ne peut pas être écrit : un dossier occupe déjà son nom.
        fs::create_dir(dossier.chemin().join("fils.md.tmp")).unwrap();
        let erreur = memoire.ouvrir_fil("colis", "Livrer un colis.").unwrap_err().0;
        assert!(
            erreur.starts_with("La mémoire n'a pas pu être écrite (")
                && erreur.ends_with(") : rien n'a changé.")
        );
        assert!(memoire.fils.is_empty() && !dossier.chemin().join("fils.md").exists());
    }

    #[test]
    fn les_souvenirs_se_relisent() {
        let dossier = DossierTemporaire::new();
        let mut memoire = memoire_de(dossier.chemin());
        memoire
            .ajouter_souvenir("## Jour 1, après-midi — La ruelle\n\nKaito repousse deux gangers.")
            .unwrap();
        memoire
            .ajouter_souvenir("## Jour 1, nuit — Chez Mori\n\nMori le recoud.")
            .unwrap();
        assert_eq!(memoire_de(dossier.chemin()).souvenirs, memoire.souvenirs);
        assert_eq!(memoire.souvenirs.len(), 2);
    }

    #[test]
    fn un_fichier_retouche_a_la_main_reste_lisible() {
        let dossier = DossierTemporaire::new();
        ecrire_texte(
            &dossier.chemin().join("pnj.md"),
            "# PNJ\n\n## Hana (hana)\n- Rôle : la sœur de Kaito\n- Attitude : aimante\n\n## Section cassée\nn'importe quoi\n",
        )
        .unwrap();
        let memoire = memoire_de(dossier.chemin());
        assert_eq!(memoire.pnj.keys().collect::<Vec<_>>(), ["hana"]);
        assert_eq!(memoire.pnj["hana"].etat, VIVANT);
    }

    #[test]
    fn le_bloc_est_borne() {
        let mut memoire = Memoire::default();
        assert_eq!(memoire.bloc(BLOC_MAX), "");
        memoire
            .ouvrir_fil("dette", "Effacer la dette envers Arasaka.")
            .unwrap();
        memoire.ouvrir_fil("colis", "Livrer un colis.").unwrap();
        memoire.clore_fil("colis", "Livré.").unwrap();
        memoire
            .noter_pnj("mori", "Doc Mori", "charcudoc", "amical")
            .unwrap();
        for jour in 1..=30 {
            let souvenir = format!(
                "## Jour {jour}, matin — Scène {jour}\n\n{}",
                "Il se passe des choses. ".repeat(10)
            );
            memoire.ajouter_souvenir(&souvenir).unwrap();
        }
        let bloc = memoire.bloc(2000);
        assert!(bloc.chars().count() <= 2000);
        assert!(bloc.contains("- dette : Effacer la dette") && !bloc.contains("colis"));
        assert!(bloc.contains("Doc Mori (mori) — charcudoc — attitude : amical"));
        assert!(bloc.contains("#### Jour 30, matin — Scène 30")); // le plus récent, en entier
        assert!(bloc.contains("souvenirs plus anciens"));
        assert!(bloc.find("Scène 29").unwrap() < bloc.find("Scène 30").unwrap());
        // Relevé avec le moteur Python de la 0.3 (même scénario, bloc(limite=2000)).
        let titres: String = (21..=24)
            .map(|j| format!("- Jour {j}, matin — Scène {j}\n"))
            .collect();
        let debut = format!(
            "### Fils ouverts\n- dette : Effacer la dette envers Arasaka.\n\n### PNJ connus\n\
             - Doc Mori (mori) — charcudoc — attitude : amical\n\n\
             ### Souvenirs (du plus ancien au plus récent)\n- (20 souvenirs plus anciens, dans souvenirs.md)\n\
             {titres}\n#### Jour 25, matin — Scène 25\n\n"
        );
        assert!(bloc.starts_with(&debut), "{bloc}");
        let dernier = "Il se passe des choses. ".repeat(10);
        assert!(bloc.ends_with(&format!(
            "\n\n#### Jour 30, matin — Scène 30\n\n{}",
            dernier.trim_end()
        )));
        assert_eq!(bloc.chars().count(), 1971);
        memoire.marquer_etat("mori", MORT).unwrap();
        assert!(memoire.bloc(BLOC_MAX).contains("attitude : amical [mort]"));
    }

    #[test]
    fn les_fichiers_s_ecrivent_comme_en_python() {
        let dossier = DossierTemporaire::new();
        let mut memoire = memoire_de(dossier.chemin());
        memoire
            .noter_pnj("doc_mori", "Doc  Mori", "charcudoc", "méfiant")
            .unwrap();
        memoire.noter_pnj("hana", "Hana", "sa sœur", "aimante").unwrap();
        memoire.marquer_etat("doc_mori", MORT).unwrap();
        memoire.ouvrir_fil("dette", "Effacer la dette.").unwrap();
        memoire.ouvrir_fil("colis", "Livrer un colis.").unwrap();
        memoire.clore_fil("dette", "Payée.").unwrap();
        // Relevé avec le moteur Python de la 0.3 (même scénario).
        let pnj = "# PNJ de la campagne\n\n## Doc Mori (doc_mori)\n- Rôle : charcudoc\n- Attitude : méfiant\n\
                   - État : mort\n\n## Hana (hana)\n- Rôle : sa sœur\n- Attitude : aimante\n- État : vivant\n";
        let fils = "# Fils de la campagne\n\n## dette\n- Fil : Effacer la dette.\n- Issue : Payée.\n\n## colis\n\
                    - Fil : Livrer un colis.\n";
        assert_eq!(
            fs::read(dossier.chemin().join("pnj.md")).unwrap(),
            texte_pour_le_disque(pnj).as_bytes()
        );
        assert_eq!(
            fs::read(dossier.chemin().join("fils.md")).unwrap(),
            texte_pour_le_disque(fils).as_bytes()
        );
    }
}
