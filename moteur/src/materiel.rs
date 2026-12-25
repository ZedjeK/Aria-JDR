//! Le matériel du PC : cartes graphiques NVIDIA (VRAM) et processeur.
//!
//! Sert à choisir le modèle du MJ et ses réglages (voir `optimiseur`). L'empreinte du PC permet de savoir quand
//! refaire la qualification : si la carte graphique change, le profil enregistré ne vaut plus.

use std::path::PathBuf;
use std::process::Command;

pub const MIO: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarteGraphique {
    pub nom: String,
    /// En octets.
    pub vram_totale: u64,
    pub vram_libre: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Materiel {
    pub cartes: Vec<CarteGraphique>,
    pub coeurs: Option<usize>,
}

impl Materiel {
    /// La VRAM libre de la plus grosse carte (un modèle ne se répartit pas ici sur plusieurs cartes).
    pub fn vram_libre(&self) -> Option<u64> {
        self.cartes.iter().map(|c| c.vram_libre).max()
    }

    pub fn vram_totale(&self) -> Option<u64> {
        self.cartes.iter().map(|c| c.vram_totale).max()
    }

    /// Ce qui change le résultat de la qualification : la carte graphique et sa VRAM.
    pub fn empreinte(&self) -> String {
        // Comme max() de Python, la première carte gagne en cas d'égalité.
        let mut plus_grosse: Option<&CarteGraphique> = None;
        for carte in &self.cartes {
            if plus_grosse.is_none_or(|p| carte.vram_totale > p.vram_totale) {
                plus_grosse = Some(carte);
            }
        }
        match plus_grosse {
            Some(c) => format!("{} ({} Mio)", c.nom, c.vram_totale / MIO),
            None => "sans carte NVIDIA".to_string(),
        }
    }
}

/// Lit la sortie de « nvidia-smi --query-gpu=name,memory.total,memory.free --format=csv,noheader,nounits ».
pub fn lire_nvidia_smi(sortie: &str) -> Vec<CarteGraphique> {
    sortie
        .trim()
        .lines()
        .filter_map(|ligne| {
            let morceaux: Vec<&str> = ligne.split(',').map(str::trim).collect();
            let [nom, totale, libre] = morceaux.as_slice() else {
                return None;
            };
            Some(CarteGraphique {
                nom: (*nom).to_string(),
                vram_totale: totale.parse::<u64>().ok()? * MIO,
                vram_libre: libre.parse::<u64>().ok()? * MIO,
            })
        })
        .collect()
}

/// `nvidia-smi` par son chemin entier : un nom seul serait d'abord cherché à côté de l'exe du jeu. Le pilote le pose dans
/// `System32`, ou dans son propre dossier quand il est ancien. `None` : pas de carte NVIDIA.
#[cfg(windows)]
fn nvidia_smi() -> Option<PathBuf> {
    let dossier = |variable: &str, defaut: &str| {
        std::env::var_os(variable)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| PathBuf::from(defaut))
    };
    [
        dossier("SystemRoot", r"C:\Windows").join("System32"),
        dossier("ProgramFiles", r"C:\Program Files").join(r"NVIDIA Corporation\NVSMI"),
    ]
    .into_iter()
    .map(|d| d.join("nvidia-smi.exe"))
    .find(|p| p.is_file())
}

#[cfg(not(windows))]
fn nvidia_smi() -> Option<PathBuf> {
    Some(PathBuf::from("nvidia-smi"))
}

fn cartes() -> Vec<CarteGraphique> {
    let Some(programme) = nvidia_smi() else {
        return Vec::new();
    };
    let mut commande = Command::new(programme);
    commande.args([
        "--query-gpu=name,memory.total,memory.free",
        "--format=csv,noheader,nounits",
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        commande.creation_flags(CREATE_NO_WINDOW);
    }
    match commande.output() {
        Ok(sortie) => lire_nvidia_smi(&String::from_utf8_lossy(&sortie.stdout)),
        // nvidia-smi ne se lance pas : comme s'il n'y avait pas de carte NVIDIA.
        Err(_) => Vec::new(),
    }
}

/// Le matériel de ce PC.
pub fn scanner() -> Materiel {
    Materiel {
        cartes: cartes(),
        coeurs: std::thread::available_parallelism().ok().map(usize::from),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn carte(nom: &str, totale: u64, libre: u64) -> CarteGraphique {
        CarteGraphique {
            nom: nom.to_string(),
            vram_totale: totale * MIO,
            vram_libre: libre * MIO,
        }
    }

    #[test]
    fn lecture_de_nvidia_smi() {
        let cartes = lire_nvidia_smi("NVIDIA GeForce RTX 4080 SUPER, 16376, 15061\nligne cassée\n");
        assert_eq!(cartes, [carte("NVIDIA GeForce RTX 4080 SUPER", 16376, 15061)]);
    }

    #[test]
    fn empreinte_et_vram() {
        let pc = Materiel {
            cartes: vec![
                carte("RTX 3060", 12288, 11000),
                carte("RTX 4080 SUPER", 16376, 15061),
            ],
            coeurs: Some(20),
        };
        assert_eq!(pc.empreinte(), "RTX 4080 SUPER (16376 Mio)");
        assert_eq!(pc.vram_libre(), Some(15061 * MIO));
        let sans = Materiel {
            cartes: Vec::new(),
            coeurs: Some(4),
        };
        assert_eq!(sans.empreinte(), "sans carte NVIDIA");
        assert_eq!(sans.vram_libre(), None);
    }
}
