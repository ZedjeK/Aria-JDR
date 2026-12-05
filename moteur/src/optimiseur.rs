//! Les réglages du MJ selon le matériel : quel modèle, quel contexte, quel cache, MTP ou non.
//!
//! Le MJ prend le contexte juste suffisant (`CONTEXTE_CIBLE`) : les outils, le prompt, la mémoire de campagne et
//! l'historique récent. Le reste de la VRAM est laissé libre, pour d'autres applis. Un modèle qui ne tient pas entier
//! sur la carte graphique est écarté : à moitié en RAM, il serait trop lent pour jouer, et un modèle plus petit du
//! catalogue fera mieux.
//!
//! Ce sont des estimations : l'essai réel (`llm`) les confirme, et descend d'un cran si besoin.

use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::gguf;

pub const GIO: u64 = 1024 * 1024 * 1024;
/// Le prompt du MJ avec ses outils pèse environ 14 000 jetons (mesuré le 2026-11-13 sur Qwen3.8 et Gemma 4) : en
/// dessous de ce contexte, le serveur refuse la première requête. Il n'y a donc pas de palier plus petit.
pub const CONTEXTE_CIBLE: i64 = 16384;
/// Tampons de calcul et contexte CUDA (mesuré par Aria-Pilote : 0,2 à 1,1 Gio) : int(0.6 * Gio).
pub const SURCOUT: u64 = 644_245_094;
/// Le contexte de la couche MTP (mesuré : 1,9 Gio à 32k) : int(1.5 * Gio).
pub const SURCOUT_MTP: u64 = 1_610_612_736;
/// VRAM toujours laissée libre pour Windows : int(0.5 * Gio).
pub const MARGE: u64 = 536_870_912;
/// Jetons traités d'un coup par le serveur : une couche à fenêtre garde sa fenêtre plus un lot, au plus.
pub const LOT: i64 = 2048;

/// Un modèle que le jeu sait faire jouer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModeleConnu {
    pub nom: &'static str,
    pub fichier: &'static str,
    /// Sur Hugging Face.
    pub depot: &'static str,
}

/// Du meilleur au plus léger : le premier qui tient en VRAM et passe le banc devient le MJ.
pub const CATALOGUE: [ModeleConnu; 6] = [
    ModeleConnu {
        nom: "Qwen3.8 27B",
        fichier: "Qwen3.8-27B-UD-Q3_K_XL.gguf",
        depot: "unsloth/Qwen3.8-27B-GGUF",
    },
    ModeleConnu {
        nom: "Gemma 4 26B",
        fichier: "gemma-4-26B-A4B-it-UD-Q3_K_XL.gguf",
        depot: "unsloth/gemma-4-26B-A4B-it-GGUF",
    },
    ModeleConnu {
        nom: "Bonsai 2 27B",
        fichier: "Ternary-Bonsai-2-27B-PQ2_0.gguf",
        depot: "prism-ml/Ternary-Bonsai-2-27B-gguf",
    },
    ModeleConnu {
        nom: "Bonsai 2 9B",
        fichier: "Ternary-Bonsai-2-9B-PQ2_0.gguf",
        depot: "prism-ml/Ternary-Bonsai-2-9B-gguf",
    },
    ModeleConnu {
        nom: "Bonsai 2 4B",
        fichier: "Ternary-Bonsai-2-4B-PQ2_0.gguf",
        depot: "prism-ml/Ternary-Bonsai-2-4B-gguf",
    },
    ModeleConnu {
        nom: "Bonsai 2 2B",
        fichier: "Ternary-Bonsai-2-2B-PQ2_0.gguf",
        depot: "prism-ml/Ternary-Bonsai-2-2B-gguf",
    },
];

/// Le cache de contexte, par valeur stockée.
fn octets_par_valeur(cache: &str) -> f64 {
    if cache == "q8_0" { 34.0 / 32.0 } else { 2.0 }
}

/// Les réglages du serveur llama pour un modèle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reglages {
    pub contexte: i64,
    /// « f16 » ou « q8_0 ».
    pub cache: String,
    pub mtp: bool,
}

impl Reglages {
    pub fn new(contexte: i64) -> Self {
        Self {
            contexte,
            cache: "f16".to_string(),
            mtp: false,
        }
    }

    pub fn avec_cache(contexte: i64, cache: &str) -> Self {
        Self {
            contexte,
            cache: cache.to_string(),
            mtp: false,
        }
    }

    /// Les options de llama-server qui correspondent.
    pub fn arguments(&self) -> Vec<String> {
        // Un seul joueur : un seul emplacement.
        let mut args: Vec<String> = ["-c", &self.contexte.to_string(), "-ngl", "99", "-np", "1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        if self.cache != "f16" {
            // Compresser V exige la flash attention.
            for s in ["-ctk", &self.cache, "-ctv", &self.cache, "-fa", "on"] {
                args.push(s.to_string());
            }
        }
        if self.mtp {
            args.push("--spec-type".to_string());
            args.push("draft-mtp".to_string());
        }
        args
    }
}

impl fmt::Display for Reglages {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}k, cache {}", self.contexte.div_euclid(1024), self.cache)?;
        if self.mtp {
            f.write_str(", MTP")?;
        }
        Ok(())
    }
}

/// Un modèle présent sur le disque, avec ce qu'en dit son en-tête.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Modele {
    pub nom: String,
    pub chemin: PathBuf,
    /// En octets.
    pub taille: u64,
    /// Valeurs du cache de contexte par jeton.
    pub valeurs_kv: i64,
    pub a_mtp: bool,
    pub contexte_max: i64,
    /// Valeurs par jeton des couches à fenêtre glissante.
    pub valeurs_fenetre: i64,
    /// Jetons que ces couches gardent, quel que soit le contexte.
    pub fenetre: i64,
}

/// Une métadonnée entière non nulle (`x or …` en Python).
fn entier_vrai(v: Option<&Value>) -> Option<i64> {
    v.and_then(Value::as_i64).filter(|n| *n != 0)
}

/// Une valeur entière ou une liste d'entiers (les têtes, données couche par couche ou pour toutes).
enum ParCouche {
    Une(i64),
    Liste(Vec<i64>),
}

fn par_couche(v: Option<&Value>) -> Option<ParCouche> {
    match v? {
        Value::Number(n) => n.as_i64().map(ParCouche::Une),
        Value::Array(liste) => Some(ParCouche::Liste(liste.iter().filter_map(Value::as_i64).collect())),
        _ => None,
    }
}

/// Valeurs du cache (K + V) par jeton de contexte, ou `None` si l'en-tête ne le dit pas.
pub fn valeurs_kv_par_jeton(meta: &Map<String, Value>) -> Option<i64> {
    cache_du_modele(meta).map(|c| c.0)
}

/// Le cache de contexte : (valeurs par jeton, valeurs par jeton des couches à fenêtre, jetons de la fenêtre), ou
/// `None` si l'en-tête ne le dit pas.
///
/// Les architectures hybrides (Qwen3.8, Bonsai 2…) n'ont une attention classique qu'une couche sur N
/// (`full_attention_interval`) ; les autres couches ont un état de taille fixe, négligeable. Gemma 4 donne ses têtes
/// couche par couche, et dit lesquelles ont une fenêtre glissante (`sliding_window_pattern`), avec des clés et des
/// valeurs plus courtes (`key_length_swa`). Ces couches ne gardent que leur fenêtre (`sliding_window`), plus un lot
/// de jetons : on les compte à part, avec ce majorant. Si l'en-tête ne donne pas la taille de la fenêtre, elles sont
/// comptées comme des couches ordinaires.
pub fn cache_du_modele(meta: &Map<String, Value>) -> Option<(i64, i64, i64)> {
    let couches = entier_vrai(gguf::cle(meta, "block_count"))?;
    let tetes = match par_couche(gguf::cle(meta, "attention.head_count"))? {
        ParCouche::Une(n) => n,
        ParCouche::Liste(l) => l.into_iter().max()?,
    };
    if tetes == 0 {
        return None;
    }
    let tetes_kv = match gguf::cle(meta, "attention.head_count_kv") {
        Some(Value::Number(n)) if n.as_i64().is_some_and(|x| x != 0) => ParCouche::Une(n.as_i64()?),
        Some(Value::Array(l)) if !l.is_empty() => {
            ParCouche::Liste(l.iter().filter_map(Value::as_i64).collect())
        }
        Some(Value::Number(_)) | None => ParCouche::Une(tetes),
        Some(Value::Array(_)) => ParCouche::Une(tetes),
        // Un tableau trop long pour être lu (`{"longueur": n}`) : on ne sait pas, et on le dit.
        Some(_) => return None,
    };
    let dimension = entier_vrai(gguf::cle(meta, "embedding_length"))
        .unwrap_or(0)
        .div_euclid(tetes);
    let k = entier_vrai(gguf::cle(meta, "attention.key_length")).unwrap_or(dimension);
    let v = entier_vrai(gguf::cle(meta, "attention.value_length")).unwrap_or(dimension);
    if k == 0 || v == 0 {
        return None;
    }
    let glissantes: Option<Vec<i64>> = match gguf::cle(meta, "attention.sliding_window_pattern") {
        Some(Value::Array(l)) => Some(
            l.iter()
                .map(|x| x.as_i64().unwrap_or(i64::from(x.as_bool() == Some(true))))
                .collect(),
        ),
        _ => None,
    };
    if matches!(tetes_kv, ParCouche::Liste(_)) || glissantes.is_some() {
        let courtes = entier_vrai(gguf::cle(meta, "attention.key_length_swa")).unwrap_or(k)
            + entier_vrai(gguf::cle(meta, "attention.value_length_swa")).unwrap_or(v);
        let fenetre = match gguf::cle(meta, "attention.sliding_window").and_then(Value::as_i64) {
            Some(f) if f > 0 => f + LOT,
            _ => 0,
        };
        let (mut entieres, mut sous_fenetre) = (0i64, 0i64);
        for couche in 0..couches {
            let indice = usize::try_from(couche).ok();
            let par = match &tetes_kv {
                ParCouche::Une(n) => *n,
                ParCouche::Liste(l) => indice
                    .and_then(|i| l.get(i).copied())
                    .or_else(|| l.iter().copied().max())
                    .unwrap_or(0),
            };
            let glissante = glissantes
                .as_ref()
                .and_then(|g| indice.and_then(|i| g.get(i)))
                .is_some_and(|x| *x != 0);
            if glissante && fenetre != 0 {
                sous_fenetre += par * courtes;
            } else {
                entieres += par * if glissante { courtes } else { k + v };
            }
        }
        if entieres == 0 && sous_fenetre == 0 {
            return None;
        }
        return Some((
            entieres,
            sous_fenetre,
            if sous_fenetre != 0 { fenetre } else { 0 },
        ));
    }
    let ParCouche::Une(tetes_kv) = tetes_kv else {
        return None;
    };
    let couches_attention = match gguf::cle(meta, "full_attention_interval").and_then(Value::as_i64) {
        Some(intervalle) if intervalle > 1 => couches.div_euclid(intervalle),
        _ => couches,
    };
    Some((couches_attention * tetes_kv * (k + v), 0, 0))
}

/// Lit l'en-tête d'un modèle ; `None` s'il est illisible ou incomplet.
pub fn decrire(chemin: &Path, nom: Option<&str>) -> Option<Modele> {
    let meta = gguf::lire_metadonnees(chemin).ok()?;
    let (valeurs_kv, valeurs_fenetre, fenetre) = cache_du_modele(&meta)?;
    let taille = std::fs::metadata(chemin).ok()?.len();
    let nom = nom.map(str::to_string).unwrap_or_else(|| {
        chemin
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    Some(Modele {
        nom,
        chemin: chemin.to_path_buf(),
        taille,
        valeurs_kv,
        a_mtp: entier_vrai(gguf::cle(&meta, "nextn_predict_layers")).is_some(),
        contexte_max: entier_vrai(gguf::cle(&meta, "context_length")).unwrap_or(CONTEXTE_CIBLE),
        valeurs_fenetre,
        fenetre,
    })
}

/// La VRAM qu'occupera le modèle avec ces réglages, en octets.
pub fn vram_estimee(modele: &Modele, reglages: &Reglages) -> u64 {
    let jetons = modele.valeurs_kv * reglages.contexte
        + modele.valeurs_fenetre * modele.fenetre.min(reglages.contexte);
    let cache = jetons as f64 * octets_par_valeur(&reglages.cache);
    let mtp = if reglages.mtp { SURCOUT_MTP } else { 0 };
    // int(...) de Python : troncature vers zéro.
    (modele.taille as f64 + cache + SURCOUT as f64 + mtp as f64) as u64
}

/// Les réglages à essayer, du plus confortable au plus économe.
pub fn paliers(modele: &Modele) -> Vec<Reglages> {
    let cible = CONTEXTE_CIBLE.min(modele.contexte_max);
    let sans_mtp = [Reglages::new(cible), Reglages::avec_cache(cible, "q8_0")];
    let mut liste = Vec::new();
    if modele.a_mtp {
        liste.extend(sans_mtp.iter().cloned().map(|r| Reglages { mtp: true, ..r }));
    }
    liste.extend(sans_mtp);
    liste
}

/// La VRAM libre qu'il faut pour le palier le plus économe, marge comprise.
pub fn vram_requise(modele: &Modele) -> u64 {
    paliers(modele)
        .iter()
        .map(|r| vram_estimee(modele, r))
        .min()
        .unwrap_or(0)
        + MARGE
}

/// Les paliers qui tiennent dans la VRAM libre (marge comprise), dans l'ordre où les essayer.
pub fn planifier(modele: &Modele, vram_libre: Option<u64>) -> Vec<Reglages> {
    let Some(libre) = vram_libre else {
        return Vec::new();
    };
    paliers(modele)
        .into_iter()
        .filter(|r| vram_estimee(modele, r) + MARGE <= libre)
        .collect()
}

/// Les modèles du catalogue présents dans le dossier, du meilleur au plus léger.
pub fn modeles_presents(dossier: &Path) -> Vec<Modele> {
    CATALOGUE
        .iter()
        .filter_map(|connu| {
            let chemin = dossier.join(connu.fichier);
            if chemin.is_file() {
                decrire(&chemin, Some(connu.nom))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gguf::tests::{Dossier, ecrire_gguf, meta_qwen};
    use serde_json::json;

    fn carte(meta: &[(&str, Value)]) -> Map<String, Value> {
        meta.iter().map(|(c, v)| (c.to_string(), v.clone())).collect()
    }

    fn modele(taille_gio: f64, mtp: bool) -> Modele {
        Modele {
            nom: "Test".into(),
            chemin: PathBuf::new(),
            taille: (taille_gio * GIO as f64) as u64,
            valeurs_kv: valeurs_kv_par_jeton(&carte(&meta_qwen())).unwrap(),
            a_mtp: mtp,
            contexte_max: 262_144,
            valeurs_fenetre: 0,
            fenetre: 0,
        }
    }

    #[test]
    fn description_d_un_modele() {
        let dossier = Dossier::nouveau("optimiseur-decrire");
        let chemin = dossier.0.join("qwen.gguf");
        let mut meta = meta_qwen();
        meta.push(("qwen35.nextn_predict_layers", json!(1)));
        ecrire_gguf(&chemin, &meta);
        let m = decrire(&chemin, Some("Qwen")).unwrap();
        assert_eq!(
            (m.nom.as_str(), m.a_mtp, m.contexte_max, m.valeurs_kv),
            ("Qwen", true, 262_144, 16 * 4 * 512)
        );
        let faux = dossier.0.join("faux.gguf");
        std::fs::write(&faux, b"PASGGUF").unwrap();
        assert!(decrire(&faux, None).is_none());
    }

    #[test]
    fn cache_d_un_modele_hybride() {
        // 16 couches d'attention × 4 têtes K/V × (256 + 256) : 1 Gio de cache en f16 pour 16k jetons.
        let m = modele(0.0, false);
        assert_eq!(m.valeurs_kv * 2 * 16384, GIO as i64);
        assert_eq!(
            vram_estimee(&m, &Reglages::new(16384)),
            (GIO as f64 + 0.6 * GIO as f64) as u64
        );
    }

    #[test]
    fn cache_d_un_modele_a_fenetres_glissantes() {
        let meta = carte(&[
            ("general.architecture", json!("gemma4")),
            ("gemma4.block_count", json!(6)),
            ("gemma4.embedding_length", json!(2816)),
            ("gemma4.attention.head_count", json!(16)),
            ("gemma4.attention.head_count_kv", json!([8, 8, 8, 8, 8, 2])),
            ("gemma4.attention.key_length", json!(512)),
            ("gemma4.attention.value_length", json!(512)),
            ("gemma4.attention.key_length_swa", json!(256)),
            ("gemma4.attention.value_length_swa", json!(256)),
            (
                "gemma4.attention.sliding_window_pattern",
                json!([1, 1, 1, 1, 1, 0]),
            ),
            ("gemma4.attention.sliding_window", json!(1024)),
        ]);
        let cache = cache_du_modele(&meta).unwrap();
        assert_eq!(cache, (2 * (512 + 512), 5 * 8 * (256 + 256), 1024 + LOT));
        assert_eq!(valeurs_kv_par_jeton(&meta), Some(2 * (512 + 512)));
        let m = Modele {
            nom: "Gemma".into(),
            chemin: PathBuf::new(),
            taille: 0,
            valeurs_kv: cache.0,
            a_mtp: false,
            contexte_max: 262_144,
            valeurs_fenetre: cache.1,
            fenetre: cache.2,
        };
        let ecart = vram_estimee(&m, &Reglages::new(32768)) - vram_estimee(&m, &Reglages::new(16384));
        assert_eq!(ecart, 2 * (512 + 512) * 2 * 16384);
        assert!(vram_estimee(&m, &Reglages::new(1024)) < vram_estimee(&m, &Reglages::new(4096)));
        let mut sans = meta.clone();
        sans.shift_remove("gemma4.attention.sliding_window");
        assert_eq!(
            cache_du_modele(&sans),
            Some((5 * 8 * (256 + 256) + 2 * (512 + 512), 0, 0))
        );
        let mut long = meta.clone();
        long.insert("gemma4.attention.head_count_kv".into(), json!({"longueur": 9000}));
        assert_eq!(cache_du_modele(&long), None);
    }

    #[test]
    fn paliers_avec_et_sans_mtp() {
        let noms: Vec<String> = paliers(&modele(7.0, false))
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(noms, ["16k, cache f16", "16k, cache q8_0"]);
        assert_eq!(
            vram_requise(&modele(7.0, false)),
            vram_estimee(&modele(7.0, false), &Reglages::avec_cache(16384, "q8_0")) + MARGE
        );
        let noms: Vec<String> = paliers(&modele(7.0, true))
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(&noms[..2], ["16k, cache f16, MTP", "16k, cache q8_0, MTP"]);
    }

    #[test]
    fn planifier_selon_la_vram() {
        let (bonsai, qwen) = (modele(6.7, false), modele(12.25, true));
        let vram = (14.7 * GIO as f64) as u64;
        assert_eq!(planifier(&bonsai, Some(vram))[0], Reglages::new(16384));
        assert!(planifier(&qwen, Some(vram)).iter().all(|r| !r.mtp));
        assert!(planifier(&qwen, Some(8 * GIO)).is_empty());
        assert!(planifier(&bonsai, None).is_empty());
    }

    #[test]
    fn arguments_du_serveur() {
        let r = Reglages {
            contexte: 12288,
            cache: "q8_0".into(),
            mtp: true,
        };
        assert_eq!(
            r.arguments(),
            [
                "-c",
                "12288",
                "-ngl",
                "99",
                "-np",
                "1",
                "-ctk",
                "q8_0",
                "-ctv",
                "q8_0",
                "-fa",
                "on",
                "--spec-type",
                "draft-mtp"
            ]
        );
    }
}
