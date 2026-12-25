//! Le dossier d'une campagne : sa sauvegarde, ses souvenirs et la fiche du combat en cours.
//!
//! Chaque campagne a son propre dossier dans `.Aria-JDR\campagnes` : deux campagnes ne partagent jamais leurs
//! souvenirs. Le moteur écrit tout ; le MJ lit. Une campagne supprimée part dans `.Aria-JDR\corbeille`, d'où elle
//! peut être restaurée.
//!
//! - `souvenirs.md` : le journal de la campagne. Chaque combat terminé y ajoute ses moments forts (racontés par
//!   le MJ) et son résultat (écrit par le moteur) ; chaque scène terminée, les siens.
//! - `pnj.md` et `fils.md` : les PNJ rencontrés et les fils de l'histoire (voir [`crate::memoire`]).
//! - `univers.json` : l'univers de la campagne, écrit une fois par le générateur (une copie figée).
//! - `combat.md` : la fiche du combat en cours, réécrite à chaque fin de round, puis supprimée quand le combat
//!   est versé dans les souvenirs.
//!
//! Le dossier des données (`%USERPROFILE%\.Aria-JDR`) est toujours passé en paramètre : rien n'est en dur.
//!
//! Les fichiers sont écrits comme le faisait le moteur Python de la 0.3, en mode texte : sous Windows, chaque fin
//! de ligne devient « \r\n ». À la lecture, « \r\n » et « \r » redeviennent « \n ». Les deux versions relisent
//! ainsi les fichiers l'une de l'autre, octet pour octet.

use std::borrow::Cow;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// La longueur maximale d'un nom de campagne.
const NOM_MAX: usize = 40;

/// Le dossier des campagnes, dans le dossier des données.
pub fn racine(donnees: &Path) -> PathBuf {
    donnees.join("campagnes")
}

/// La corbeille des campagnes, dans le dossier des données.
pub fn corbeille(donnees: &Path) -> PathBuf {
    donnees.join("corbeille")
}

/// Le nom de dossier d'une campagne (minuscules, chiffres, tirets), ou `None` s'il ne convient pas.
pub fn nom_valide(texte: &str) -> Option<String> {
    let mut nom = String::new();
    let mut dans_un_blanc = false;
    // Les blancs et les « _ » qui se suivent deviennent un seul tiret, comme re.sub(r"[\s_]+", "-", …).
    for c in strip_python(texte).to_lowercase().chars() {
        if espace_python(c) || c == '_' {
            if !dans_un_blanc {
                nom.push('-');
            }
            dans_un_blanc = true;
        } else {
            nom.push(c);
            dans_un_blanc = false;
        }
    }
    let mut lettres = nom.chars();
    let premiere_valide = lettres
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let reste_valide = lettres.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    (premiere_valide && reste_valide && nom.chars().count() <= NOM_MAX).then_some(nom)
}

/// Les campagnes existantes : les dossiers qui ont un univers ou une sauvegarde, triés par nom.
pub fn noms(donnees: &Path) -> io::Result<Vec<String>> {
    let racine = racine(donnees);
    if !racine.is_dir() {
        return Ok(Vec::new());
    }
    let mut noms = Vec::new();
    for entree in fs::read_dir(&racine)? {
        let chemin = entree?.path();
        if chemin.is_dir()
            && (chemin.join("univers.json").is_file() || chemin.join("sauvegarde.json").is_file())
            && let Some(nom) = nom_de(&chemin)
        {
            noms.push(nom);
        }
    }
    noms.sort();
    Ok(noms)
}

/// Vrai si ce nom est pris par une campagne. Une création arrêtée avant son univers ne laisse que son type
/// (`campagne.json`) : elle n'apparaît nulle part, et son nom reste libre.
pub fn nom_pris(donnees: &Path, nom: &str) -> bool {
    let dossier = racine(donnees).join(nom);
    dossier.exists() && !abandonnee(&dossier)
}

/// Le dossier d'une création arrêtée avant son univers : rien d'autre que son type, ou un fichier à moitié écrit.
fn abandonnee(dossier: &Path) -> bool {
    const RESTES: [&str; 3] = ["campagne.json", "campagne.json.tmp", "univers.json.tmp"];
    fs::read_dir(dossier).is_ok_and(|entrees| {
        entrees.into_iter().all(|e| {
            e.is_ok_and(|e| {
                e.path().is_file() && e.file_name().to_str().is_some_and(|nom| RESTES.contains(&nom))
            })
        })
    })
}

/// Une date et une heure, pour nommer une campagne jetée dans la corbeille (« nom_AAAAMMJJ-HHMMSS »).
///
/// Le moteur Python prenait l'heure locale ; la bibliothèque standard de Rust ne la connaît pas : c'est à
/// l'appelant de la donner (l'appli la lit dans Windows), ou de se contenter de l'heure UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Horodatage {
    pub annee: i64,
    pub mois: u32,
    pub jour: u32,
    pub heure: u32,
    pub minute: u32,
    pub seconde: u32,
}

impl Horodatage {
    /// La date et l'heure d'un instant compté en secondes depuis le 1er janvier 1970 (ajouter le décalage
    /// horaire pour avoir l'heure locale).
    pub fn depuis_unix(secondes: i64) -> Self {
        let jours = secondes.div_euclid(86_400);
        let dans_le_jour = secondes.rem_euclid(86_400);
        // Le calendrier civil depuis un nombre de jours (algorithme de Howard Hinnant, « civil_from_days »).
        let z = jours + 719_468;
        let ere = z.div_euclid(146_097);
        let jour_de_l_ere = z.rem_euclid(146_097);
        let annee_de_l_ere =
            (jour_de_l_ere - jour_de_l_ere / 1460 + jour_de_l_ere / 36_524 - jour_de_l_ere / 146_096) / 365;
        let jour_de_l_annee =
            jour_de_l_ere - (365 * annee_de_l_ere + annee_de_l_ere / 4 - annee_de_l_ere / 100);
        let mp = (5 * jour_de_l_annee + 2) / 153;
        let jour = jour_de_l_annee - (153 * mp + 2) / 5 + 1;
        let mois = if mp < 10 { mp + 3 } else { mp - 9 };
        let annee = annee_de_l_ere + ere * 400 + i64::from(mois <= 2);
        // Toutes ces valeurs sont petites et positives : les conversions ne perdent rien.
        let petit = |v: i64| u32::try_from(v).unwrap_or(0);
        Self {
            annee,
            mois: petit(mois),
            jour: petit(jour),
            heure: petit(dans_le_jour / 3600),
            minute: petit(dans_le_jour % 3600 / 60),
            seconde: petit(dans_le_jour % 60),
        }
    }

    /// Maintenant, en heure UTC.
    pub fn maintenant_utc() -> Self {
        let secondes = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        Self::depuis_unix(secondes)
    }
}

impl fmt::Display for Horodatage {
    /// Comme `time.strftime('%Y%m%d-%H%M%S')`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.annee, self.mois, self.jour, self.heure, self.minute, self.seconde
        )
    }
}

/// Déplace la campagne dans la corbeille (rien n'est effacé). Renvoie son nouveau dossier.
pub fn supprimer(donnees: &Path, nom: &str, quand: Horodatage) -> io::Result<PathBuf> {
    verifier_composant(nom)?;
    let corbeille = corbeille(donnees);
    fs::create_dir_all(&corbeille)?;
    let cible = corbeille.join(format!("{nom}_{quand}"));
    fs::rename(racine(donnees).join(nom), &cible)?;
    Ok(cible)
}

/// Les dossiers de la corbeille : « nom_date-heure », triés.
pub fn jetees(donnees: &Path) -> io::Result<Vec<String>> {
    let corbeille = corbeille(donnees);
    if !corbeille.is_dir() {
        return Ok(Vec::new());
    }
    let mut jetees = Vec::new();
    for entree in fs::read_dir(&corbeille)? {
        let chemin = entree?.path();
        if chemin.is_dir()
            && let Some(nom) = nom_de(&chemin)
        {
            jetees.push(nom);
        }
    }
    jetees.sort();
    Ok(jetees)
}

/// Remet une campagne de la corbeille à sa place. `None` si une campagne du même nom existe déjà.
pub fn restaurer(donnees: &Path, jetee: &str) -> io::Result<Option<String>> {
    verifier_composant(jetee)?;
    let nom = jetee.rsplit_once('_').map_or(jetee, |(nom, _)| nom);
    verifier_composant(nom)?;
    let racine = racine(donnees);
    if nom_pris(donnees, nom) {
        return Ok(None);
    }
    let place = racine.join(nom);
    if place.exists() {
        // une création abandonnée : rien à garder
        fs::remove_dir_all(&place)?;
    }
    fs::create_dir_all(&racine)?;
    fs::rename(corbeille(donnees).join(jetee), racine.join(nom))?;
    Ok(Some(nom.to_string()))
}

/// Efface pour de bon ce que contient la corbeille. Renvoie le nombre de campagnes effacées.
pub fn vider_corbeille(donnees: &Path) -> io::Result<usize> {
    let nombre = jetees(donnees)?.len();
    // Comme shutil.rmtree(…, ignore_errors=True) : ce qui n'a pas pu être effacé le sera la prochaine fois.
    let _ = fs::remove_dir_all(corbeille(donnees));
    Ok(nombre)
}

/// Le dossier d'une campagne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Campagne {
    pub dossier: PathBuf,
}

impl Campagne {
    /// La campagne d'un dossier donné.
    pub fn new(dossier: impl Into<PathBuf>) -> Self {
        Self {
            dossier: dossier.into(),
        }
    }

    /// La campagne de ce nom, dans le dossier des données.
    pub fn nommee(donnees: &Path, nom: &str) -> Self {
        Self::new(racine(donnees).join(nom))
    }

    /// L'univers de la campagne, écrit une fois par le générateur : une copie figée.
    pub fn univers(&self) -> PathBuf {
        self.dossier.join("univers.json")
    }

    /// Le type de la campagne et l'expérience de départ, choisis à sa création (voir [`crate::trame`]).
    pub fn format(&self) -> PathBuf {
        self.dossier.join("campagne.json")
    }

    /// La sauvegarde de la partie.
    pub fn sauvegarde(&self) -> PathBuf {
        self.dossier.join("sauvegarde.json")
    }

    /// Le journal de la campagne.
    pub fn souvenirs(&self) -> PathBuf {
        self.dossier.join("souvenirs.md")
    }

    /// Les PNJ rencontrés.
    pub fn pnj(&self) -> PathBuf {
        self.dossier.join("pnj.md")
    }

    /// Les fils de l'histoire.
    pub fn fils(&self) -> PathBuf {
        self.dossier.join("fils.md")
    }

    /// La fiche du combat en cours.
    pub fn combat(&self) -> PathBuf {
        self.dossier.join("combat.md")
    }

    /// Au lancement d'une partie : crée le dossier, et supprime la fiche d'un combat interrompu (la sauvegarde
    /// ne garde pas l'état d'un combat, cette fiche ne correspondrait plus à rien).
    pub fn ouvrir(&self) -> io::Result<()> {
        fs::create_dir_all(&self.dossier)?;
        self.effacer_combat()
    }

    /// Réécrit la fiche du combat en cours.
    pub fn ecrire_combat(&self, fiche: &str) -> io::Result<()> {
        fs::create_dir_all(&self.dossier)?;
        ecrire_texte(&self.combat(), fiche)
    }

    /// Ajoute un souvenir à la fin du fichier. Renvoie l'erreur si l'écriture échoue.
    pub fn ajouter_souvenir(&self, souvenir: &str) -> io::Result<()> {
        fs::create_dir_all(&self.dossier)?;
        let chemin = self.souvenirs();
        let nouveau = !chemin.exists();
        let entete = if nouveau {
            "# Souvenirs de la campagne\n"
        } else {
            ""
        };
        let texte = format!("{entete}\n{}\n", strip_python(souvenir));
        let mut fichier = OpenOptions::new().create(true).append(true).open(&chemin)?;
        fichier.write_all(texte_pour_le_disque(&texte).as_bytes())
    }

    /// Supprime la fiche du combat, s'il y en a une.
    pub fn effacer_combat(&self) -> io::Result<()> {
        match fs::remove_file(self.combat()) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            autre => autre,
        }
    }
}

// --- Les fichiers texte, comme les écrit et les lit Python en mode texte ---------------------------------

/// Le texte tel que Python l'écrit en mode texte : sous Windows, chaque « \n » devient « \r\n ».
pub fn texte_pour_le_disque(texte: &str) -> Cow<'_, str> {
    if cfg!(windows) && texte.contains('\n') {
        Cow::Owned(texte.replace('\n', "\r\n"))
    } else {
        Cow::Borrowed(texte)
    }
}

/// Lit un fichier texte en UTF-8, avec les fins de ligne ramenées à « \n » (« \r\n » et « \r »), comme
/// `Path.read_text` de Python.
pub fn lire_texte(chemin: &Path) -> io::Result<String> {
    let texte = fs::read_to_string(chemin)?;
    if texte.contains('\r') {
        Ok(texte.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Ok(texte)
    }
}

/// Écrit un fichier texte en UTF-8, comme `Path.write_text` de Python (pas d'écriture atomique).
pub fn ecrire_texte(chemin: &Path, texte: &str) -> io::Result<()> {
    fs::write(chemin, texte_pour_le_disque(texte).as_bytes())
}

/// Écrit un fichier entier sans jamais laisser une version à moitié écrite : d'abord `<nom>.tmp`, puis il
/// remplace l'ancien.
pub fn ecrire_atomique(chemin: &Path, texte: &str) -> io::Result<()> {
    let mut nom = chemin.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    nom.push(".tmp");
    let temporaire = chemin.with_file_name(nom);
    {
        let mut fichier = File::create(&temporaire)?;
        fichier.write_all(texte_pour_le_disque(texte).as_bytes())?;
        fichier.sync_all()?;
    }
    fs::rename(&temporaire, chemin)
}

// --- Les chaînes, comme les traite Python ----------------------------------------------------------------

/// Un blanc pour Python (`str.isspace`, `\s`) : ceux d'Unicode, plus les séparateurs \x1c à \x1f.
pub(crate) fn espace_python(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `str.strip()` de Python.
pub(crate) fn strip_python(texte: &str) -> &str {
    texte.trim_matches(espace_python)
}

/// `str.split()` de Python, sans argument : les mots entre les blancs.
pub(crate) fn mots_python(texte: &str) -> impl Iterator<Item = &str> {
    texte.split(espace_python).filter(|mot| !mot.is_empty())
}

/// `" ".join(texte.split())` de Python : les blancs ramenés à une espace, aux bords retirés.
pub(crate) fn blancs_resserres(texte: &str) -> String {
    mots_python(texte).collect::<Vec<_>>().join(" ")
}

/// `str.splitlines()` de Python : les lignes, sans leur fin, coupées aussi sur \r, \v, \f, \x1c à \x1e, \x85,
///   et  .
pub(crate) fn lignes_python(texte: &str) -> Vec<&str> {
    let mut lignes = Vec::new();
    let mut debut = 0;
    let mut caracteres = texte.char_indices().peekable();
    while let Some((i, c)) = caracteres.next() {
        let fin_de_ligne = matches!(
            c,
            '\n' | '\r' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if !fin_de_ligne {
            continue;
        }
        lignes.push(texte.get(debut..i).unwrap_or_default());
        let mut suite = i + c.len_utf8();
        if c == '\r'
            && let Some(&(j, '\n')) = caracteres.peek()
        {
            caracteres.next();
            suite = j + 1;
        }
        debut = suite;
    }
    if debut < texte.len() {
        lignes.push(texte.get(debut..).unwrap_or_default());
    }
    lignes
}

/// Le nom d'un dossier, s'il s'écrit en UTF-8.
fn nom_de(chemin: &Path) -> Option<String> {
    chemin.file_name()?.to_str().map(str::to_string)
}

/// Refuse un nom qui sortirait du dossier où il doit rester (séparateur, « . », « .. », lecteur).
fn verifier_composant(nom: &str) -> io::Result<()> {
    let interdit = nom.is_empty() || nom == "." || nom == ".." || nom.contains(['/', '\\', ':', '\0']);
    if interdit {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Nom de campagne invalide : « {nom} »."),
        ))
    } else {
        Ok(())
    }
}

/// Un dossier temporaire pour les tests, effacé à la fin.
#[cfg(test)]
pub(crate) mod essai {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};

    static COMPTEUR: AtomicU32 = AtomicU32::new(0);

    pub(crate) struct DossierTemporaire(PathBuf);

    impl DossierTemporaire {
        pub(crate) fn new() -> Self {
            let numero = COMPTEUR.fetch_add(1, Ordering::Relaxed);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos();
            let dossier = std::env::temp_dir().join(format!(
                "aria-moteur-essai-{}-{numero}-{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dossier).unwrap();
            Self(dossier)
        }

        pub(crate) fn chemin(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for DossierTemporaire {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0); // un reste dans le dossier temporaire ne gêne personne
        }
    }
}

#[cfg(test)]
mod tests {
    use super::essai::DossierTemporaire;
    use super::*;

    /// Une campagne lançable : un univers (son contenu n'importe pas ici).
    fn une_campagne(donnees: &Path, nom: &str) {
        let c = Campagne::nommee(donnees, nom);
        c.ouvrir().unwrap();
        ecrire_texte(&c.univers(), "{}").unwrap();
    }

    #[test]
    fn le_nom_d_une_campagne() {
        assert_eq!(nom_valide("  Osaka 2091 ").as_deref(), Some("osaka-2091"));
        assert_eq!(nom_valide("ma_campagne").as_deref(), Some("ma-campagne"));
        assert_eq!(nom_valide("Néo"), None);
        assert_eq!(nom_valide(""), None);
        assert_eq!(nom_valide(&"x".repeat(41)), None);
        assert_eq!(nom_valide("../ailleurs"), None);
        assert_eq!(nom_valide(&"x".repeat(40)).map(|n| n.len()), Some(40));
        assert_eq!(nom_valide("a _\t b").as_deref(), Some("a-b"));
        assert_eq!(nom_valide("-a"), None);
    }

    #[test]
    fn ouvrir_une_campagne_efface_un_combat_interrompu() {
        let dossier = DossierTemporaire::new();
        let campagne = Campagne::new(dossier.chemin().join("neo-tokyo"));
        campagne.ecrire_combat("# Combat — round 3\n").unwrap();
        campagne.ajouter_souvenir("## Un souvenir").unwrap();
        campagne.ouvrir().unwrap();
        assert!(!campagne.combat().exists() && campagne.souvenirs().exists());
        campagne.effacer_combat().unwrap(); // sans fiche : rien à faire, pas d'erreur
    }

    #[test]
    fn les_souvenirs_s_ecrivent_comme_en_python() {
        let dossier = DossierTemporaire::new();
        let campagne = Campagne::new(dossier.chemin());
        campagne
            .ajouter_souvenir("  ## Jour 1 — La ruelle\n\nKaito fuit.\n")
            .unwrap();
        campagne.ajouter_souvenir("## Jour 2 — Chez Mori").unwrap();
        let octets = fs::read(campagne.souvenirs()).unwrap();
        // Relevé avec le moteur Python de la 0.3 (Campagne.ajouter_souvenir, deux fois).
        let attendu =
            "# Souvenirs de la campagne\n\n## Jour 1 — La ruelle\n\nKaito fuit.\n\n## Jour 2 — Chez Mori\n";
        assert_eq!(String::from_utf8(octets).unwrap(), texte_pour_le_disque(attendu));
        assert_eq!(lire_texte(&campagne.souvenirs()).unwrap(), attendu);
    }

    #[test]
    fn la_corbeille() {
        let dossier = DossierTemporaire::new();
        let donnees = dossier.chemin();
        assert!(noms(donnees).unwrap().is_empty() && jetees(donnees).unwrap().is_empty());
        une_campagne(donnees, "osaka");
        une_campagne(donnees, "zone");
        fs::create_dir_all(racine(donnees).join("vide")).unwrap(); // ni univers ni sauvegarde : pas une campagne
        assert_eq!(noms(donnees).unwrap(), ["osaka", "zone"]);
        let quand = Horodatage::depuis_unix(1_795_000_000);
        let jetee = supprimer(donnees, "osaka", quand).unwrap();
        assert_eq!(jetee, corbeille(donnees).join(format!("osaka_{quand}")));
        supprimer(donnees, "zone", Horodatage::depuis_unix(1_795_000_001)).unwrap();
        une_campagne(donnees, "zone"); // une nouvelle campagne a repris le nom
        let [osaka, zone] = jetees(donnees).unwrap().try_into().unwrap();
        assert_eq!(restaurer(donnees, &osaka).unwrap().as_deref(), Some("osaka"));
        assert_eq!(restaurer(donnees, &zone).unwrap(), None); // le nom est pris
        assert_eq!(noms(donnees).unwrap(), ["osaka", "zone"]);
        assert_eq!(jetees(donnees).unwrap().len(), 1);
        assert_eq!(vider_corbeille(donnees).unwrap(), 1);
        assert!(jetees(donnees).unwrap().is_empty());
        assert_eq!(noms(donnees).unwrap(), ["osaka", "zone"]); // vider ne touche que la corbeille
    }

    #[test]
    fn un_nom_qui_sort_du_dossier_est_refuse() {
        let dossier = DossierTemporaire::new();
        for nom in ["", "..", "../corbeille", "a\\b", "c:"] {
            assert!(
                supprimer(dossier.chemin(), nom, Horodatage::maintenant_utc()).is_err(),
                "{nom}"
            );
            assert!(restaurer(dossier.chemin(), nom).is_err(), "{nom}");
        }
    }

    #[test]
    fn l_horodatage_s_ecrit_comme_strftime() {
        // Relevé avec Python : time.strftime('%Y%m%d-%H%M%S', time.gmtime(s)).
        assert_eq!(Horodatage::depuis_unix(0).to_string(), "19700101-000000");
        assert_eq!(
            Horodatage::depuis_unix(951_782_400).to_string(),
            "20000229-000000"
        );
        assert_eq!(
            Horodatage::depuis_unix(1_795_000_000).to_string(),
            "20261118-110640"
        );
        assert_eq!(
            Horodatage::depuis_unix(4_102_444_799).to_string(),
            "20991231-235959"
        );
    }

    #[test]
    fn les_lignes_se_coupent_comme_en_python() {
        assert_eq!(
            lignes_python("a\nb\r\nc\rd\x0be\u{2028}f\n"),
            ["a", "b", "c", "d", "e", "f"]
        );
        assert_eq!(lignes_python(""), Vec::<&str>::new());
        assert_eq!(lignes_python("\n\nx"), ["", "", "x"]);
        assert_eq!(blancs_resserres("  a \t b\x1c c  "), "a b c");
        assert_eq!(strip_python("\u{a0} x \x1f"), "x");
    }
}
