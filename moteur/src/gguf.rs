//! Lecture de l'en-tête d'un fichier GGUF (les métadonnées du modèle), sans charger les poids.
//!
//! Les longs tableaux (vocabulaire du tokenizer…) sont sautés : seule leur longueur est gardée, sous la forme
//! `{"longueur": n}`. Un court tableau de nombres (une valeur par couche, par exemple) est lu. Les métadonnées sont
//! rendues en JSON, comme le `dict` de la 0.3.

use std::fs::File;
use std::io::{BufReader, Read, Seek};
use std::path::Path;

use serde_json::{Map, Value, json};
use thiserror::Error;

const MAGIE: &[u8; 4] = b"GGUF";
const CHAINE: u32 = 8;
const TABLEAU: u32 = 9;
/// Garde-fou contre un fichier corrompu.
const CHAINE_MAX: u64 = 64 * 1024 * 1024;
/// Éléments : au-delà, un tableau de nombres est sauté.
const TABLEAU_COURT: u64 = 512;

/// Un fichier qui n'est pas un GGUF lisible.
#[derive(Debug, Error)]
pub enum GgufInvalide {
    #[error("Ce n'est pas un fichier GGUF.")]
    PasGguf,
    #[error("Version GGUF {0} non prise en charge.")]
    Version(u32),
    #[error("Fichier tronqué.")]
    Tronque,
    #[error("Chaîne invalide (fichier corrompu ?).")]
    Chaine,
    #[error("Type de valeur inconnu : {0}.")]
    Type(u32),
    #[error("Lecture impossible : {0}")]
    Lecture(#[from] std::io::Error),
}

/// La taille en octets d'un scalaire GGUF, ou `None` si le type n'en est pas un.
fn taille_scalaire(type_: u32) -> Option<u64> {
    match type_ {
        0 | 1 | 7 => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

struct Lecteur<R: Read + Seek> {
    f: R,
}

impl<R: Read + Seek> Lecteur<R> {
    fn octets<const N: usize>(&mut self) -> Result<[u8; N], GgufInvalide> {
        let mut tampon = [0u8; N];
        self.f.read_exact(&mut tampon).map_err(|e| match e.kind() {
            std::io::ErrorKind::UnexpectedEof => GgufInvalide::Tronque,
            _ => GgufInvalide::Lecture(e),
        })?;
        Ok(tampon)
    }

    fn u32(&mut self) -> Result<u32, GgufInvalide> {
        Ok(u32::from_le_bytes(self.octets()?))
    }

    fn u64(&mut self) -> Result<u64, GgufInvalide> {
        Ok(u64::from_le_bytes(self.octets()?))
    }

    fn sauter(&mut self, n: u64) -> Result<(), GgufInvalide> {
        let decalage = i64::try_from(n).map_err(|_| GgufInvalide::Tronque)?;
        // `seek` jetterait le tampon : 1 Mo relu à chaque mot d'un vocabulaire qui en compte des centaines de milliers,
        // près d'une minute avant chaque partie. `seek_relative` avance dans ce qui est déjà lu.
        self.f.seek_relative(decalage)?;
        Ok(())
    }

    fn chaine(&mut self) -> Result<String, GgufInvalide> {
        let n = self.u64()?;
        if n > CHAINE_MAX {
            return Err(GgufInvalide::Chaine);
        }
        let mut tampon = Vec::new();
        let lu = (&mut self.f).take(n).read_to_end(&mut tampon)?;
        if lu as u64 != n {
            return Err(GgufInvalide::Tronque);
        }
        Ok(String::from_utf8_lossy(&tampon).into_owned())
    }

    fn scalaire(&mut self, type_: u32) -> Result<Value, GgufInvalide> {
        Ok(match type_ {
            0 => json!(u8::from_le_bytes(self.octets()?)),
            1 => json!(i8::from_le_bytes(self.octets()?)),
            2 => json!(u16::from_le_bytes(self.octets()?)),
            3 => json!(i16::from_le_bytes(self.octets()?)),
            4 => json!(self.u32()?),
            5 => json!(i32::from_le_bytes(self.octets()?)),
            6 => json!(f32::from_le_bytes(self.octets()?)),
            7 => json!(u8::from_le_bytes(self.octets()?) != 0),
            10 => json!(self.u64()?),
            11 => json!(i64::from_le_bytes(self.octets()?)),
            12 => json!(f64::from_le_bytes(self.octets()?)),
            autre => return Err(GgufInvalide::Type(autre)),
        })
    }

    fn valeur(&mut self, type_: u32) -> Result<Value, GgufInvalide> {
        if taille_scalaire(type_).is_some() {
            return self.scalaire(type_);
        }
        match type_ {
            CHAINE => Ok(Value::String(self.chaine()?)),
            TABLEAU => {
                let type_elements = self.u32()?;
                let nombre = self.u64()?;
                if let Some(taille) = taille_scalaire(type_elements) {
                    if nombre <= TABLEAU_COURT {
                        let mut liste = Vec::with_capacity(nombre as usize);
                        for _ in 0..nombre {
                            liste.push(self.scalaire(type_elements)?);
                        }
                        return Ok(Value::Array(liste));
                    }
                    self.sauter(nombre.saturating_mul(taille))?;
                } else if type_elements == CHAINE {
                    for _ in 0..nombre {
                        let n = self.u64()?;
                        self.sauter(n)?;
                    }
                } else {
                    for _ in 0..nombre {
                        self.valeur(type_elements)?;
                    }
                }
                Ok(json!({ "longueur": nombre }))
            }
            autre => Err(GgufInvalide::Type(autre)),
        }
    }
}

/// Les métadonnées d'un fichier GGUF, clé par clé.
pub fn lire_metadonnees(chemin: &Path) -> Result<Map<String, Value>, GgufInvalide> {
    lire(File::open(chemin)?)
}

fn lire<R: Read + Seek>(source: R) -> Result<Map<String, Value>, GgufInvalide> {
    let mut l = Lecteur {
        f: BufReader::with_capacity(1024 * 1024, source),
    };
    let magie: [u8; 4] = l.octets().map_err(|_| GgufInvalide::PasGguf)?;
    if &magie != MAGIE {
        return Err(GgufInvalide::PasGguf);
    }
    let version = l.u32()?;
    if version < 2 {
        return Err(GgufInvalide::Version(version));
    }
    let _nb_tenseurs = l.u64()?;
    let nb_cles = l.u64()?;
    let mut meta = Map::new();
    for _ in 0..nb_cles {
        let cle = l.chaine()?;
        let type_ = l.u32()?;
        let valeur = l.valeur(type_)?;
        meta.insert(cle, valeur);
    }
    Ok(meta)
}

/// Une métadonnée propre à l'architecture : `cle(meta, "block_count")` lit « qwen35.block_count ».
pub fn cle<'a>(meta: &'a Map<String, Value>, nom: &str) -> Option<&'a Value> {
    let architecture = meta
        .get("general.architecture")
        .and_then(Value::as_str)
        .unwrap_or("None");
    meta.get(&format!("{architecture}.{nom}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Un faux GGUF : l'en-tête seulement, avec des entiers (type 4), des chaînes (8) et des tableaux d'entiers (9).
    pub(crate) fn ecrire_gguf(chemin: &Path, meta: &[(&str, Value)]) {
        fn chaine(s: &str) -> Vec<u8> {
            let mut v = (s.len() as u64).to_le_bytes().to_vec();
            v.extend_from_slice(s.as_bytes());
            v
        }
        let mut corps = Vec::new();
        for (cle, valeur) in meta {
            corps.extend(chaine(cle));
            match valeur {
                Value::String(s) => {
                    corps.extend(8u32.to_le_bytes());
                    corps.extend(chaine(s));
                }
                Value::Array(liste) => {
                    corps.extend(9u32.to_le_bytes());
                    corps.extend(4u32.to_le_bytes());
                    corps.extend((liste.len() as u64).to_le_bytes());
                    for v in liste {
                        corps.extend((v.as_u64().unwrap() as u32).to_le_bytes());
                    }
                }
                v => {
                    corps.extend(4u32.to_le_bytes());
                    corps.extend((v.as_u64().unwrap() as u32).to_le_bytes());
                }
            }
        }
        let mut fichier = b"GGUF".to_vec();
        fichier.extend(3u32.to_le_bytes());
        fichier.extend(0u64.to_le_bytes());
        fichier.extend((meta.len() as u64).to_le_bytes());
        fichier.extend(corps);
        std::fs::write(chemin, fichier).unwrap();
    }

    /// Un dossier temporaire propre à un test, effacé à la fin.
    pub(crate) struct Dossier(pub std::path::PathBuf);

    impl Dossier {
        pub(crate) fn nouveau(nom: &str) -> Self {
            let d = std::env::temp_dir().join(format!("aria-moteur-{nom}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Self(d)
        }
    }

    impl Drop for Dossier {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn meta_qwen() -> Vec<(&'static str, Value)> {
        vec![
            ("general.architecture", json!("qwen35")),
            ("qwen35.block_count", json!(64)),
            ("qwen35.embedding_length", json!(5120)),
            ("qwen35.attention.head_count", json!(24)),
            ("qwen35.attention.head_count_kv", json!(4)),
            ("qwen35.attention.key_length", json!(256)),
            ("qwen35.attention.value_length", json!(256)),
            ("qwen35.full_attention_interval", json!(4)),
            ("qwen35.context_length", json!(262144)),
        ]
    }

    #[test]
    fn lecture_d_un_en_tete() {
        let dossier = Dossier::nouveau("gguf-en-tete");
        let chemin = dossier.0.join("test.gguf");
        let mut meta = meta_qwen();
        meta.push((
            "tokenizer.ggml.tokens",
            Value::Array((0..600).map(|i| json!(i)).collect()),
        ));
        meta.push(("qwen35.par_couche", json!([1, 2, 3])));
        ecrire_gguf(&chemin, &meta);
        let lu = lire_metadonnees(&chemin).unwrap();
        assert_eq!(lu["general.architecture"], "qwen35");
        assert_eq!(cle(&lu, "block_count"), Some(&json!(64)));
        assert_eq!(lu["tokenizer.ggml.tokens"], json!({"longueur": 600}));
        assert_eq!(lu["qwen35.par_couche"], json!([1, 2, 3]));
    }

    #[test]
    fn un_fichier_invalide_est_refuse() {
        let dossier = Dossier::nouveau("gguf-invalide");
        for contenu in [&b"PASGGUF"[..], &b"GGUF\x03\x00"[..]] {
            let chemin = dossier.0.join("faux.gguf");
            std::fs::write(&chemin, contenu).unwrap();
            assert!(lire_metadonnees(&chemin).is_err());
        }
    }

    /// Un fichier en mémoire qui compte les octets qu'on lui lit.
    struct Compteur(std::io::Cursor<Vec<u8>>, std::rc::Rc<std::cell::Cell<usize>>);

    impl Read for Compteur {
        fn read(&mut self, tampon: &mut [u8]) -> std::io::Result<usize> {
            let lus = self.0.read(tampon)?;
            self.1.set(self.1.get() + lus);
            Ok(lus)
        }
    }

    impl Seek for Compteur {
        fn seek(&mut self, ou: std::io::SeekFrom) -> std::io::Result<u64> {
            self.0.seek(ou)
        }
    }

    #[test]
    fn un_long_vocabulaire_ne_relit_pas_le_fichier_a_chaque_mot() {
        let mots = 200_000_u64;
        let mut fichier = b"GGUF".to_vec();
        fichier.extend(3u32.to_le_bytes());
        fichier.extend(0u64.to_le_bytes());
        fichier.extend(1u64.to_le_bytes());
        fichier.extend(6u64.to_le_bytes());
        fichier.extend(b"tokens");
        fichier.extend(TABLEAU.to_le_bytes());
        fichier.extend(CHAINE.to_le_bytes());
        fichier.extend(mots.to_le_bytes());
        for _ in 0..mots {
            fichier.extend(5u64.to_le_bytes());
            fichier.extend(b"motif");
        }
        let taille = fichier.len();
        let lus = std::rc::Rc::new(std::cell::Cell::new(0));
        let meta = lire(Compteur(std::io::Cursor::new(fichier), lus.clone())).unwrap();
        assert_eq!(meta["tokens"], json!({ "longueur": mots }));
        assert!(
            lus.get() <= taille,
            "{} octets lus pour un fichier de {taille}",
            lus.get()
        );
    }
}
