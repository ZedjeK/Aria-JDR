//! Le LLM du MJ : lancer llama-server (le fork PrismML de llama.cpp) et lui parler.
//!
//! Le serveur se lance avec les réglages de l'optimiseur. S'il ne démarre pas, ou laisse trop peu de VRAM libre, on
//! descend d'un palier et on réessaie (l'essai réel). On lui parle ensuite au format OpenAI, sur `127.0.0.1`
//! seulement.
//!
//! La réflexion du modèle se règle à chaque requête : `None` la laisse libre, 0 la coupe, N la limite à N jetons. Au
//! bout du budget, le serveur glisse `MESSAGE_FIN_REFLEXION` pour que le modèle conclue au lieu de continuer à
//! réfléchir dans sa réponse.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use thiserror::Error;

use crate::materiel;
use crate::optimiseur::{MARGE, Modele, Reglages};

pub const PORT: u16 = 8080;
/// Jamais de réponse sans fin, même si le modèle part en boucle.
pub const PLAFOND_JETONS: u32 = 3000;
/// Secondes.
pub const DELAI_CHARGEMENT: u64 = 300;
pub const DELAI_REPONSE: u64 = 600;
/// Le journal d'un serveur qui s'est arrêté en pleine partie, gardé à côté du nouveau.
pub const JOURNAL_ARRET: &str = "serveur_arret.log";
pub const MESSAGE_FIN_REFLEXION: &str = "Okay, time is up. I must give my final answer now.";

#[derive(Debug, Error)]
pub enum ErreurLLM {
    #[error("llama-server introuvable : {0}")]
    MoteurIntrouvable(String),
    #[error("Le serveur n'a pas répondu : {0}")]
    PasDeReponse(String),
    #[error("Lancement impossible : {0}")]
    Lancement(String),
    #[error(
        "Le serveur du MJ s'est arrêté et ne redémarre pas ; la carte graphique est peut-être occupée, ferme ce qui \
         l'utilise"
    )]
    Arrete,
}

/// La ligne de commande de llama-server.
pub fn arguments_serveur(modele: &Modele, reglages: &Reglages, port: u16) -> Vec<String> {
    let mut args = vec!["-m".to_string(), modele.chemin.to_string_lossy().into_owned()];
    args.extend(reglages.arguments());
    for s in [
        "--jinja",
        "--reasoning-budget-message",
        MESSAGE_FIN_REFLEXION,
        "--host",
        "127.0.0.1",
        "--port",
    ] {
        args.push(s.to_string());
    }
    args.push(port.to_string());
    args
}

/// Ce qu'on demande au modèle, en plus de la conversation.
#[derive(Debug, Clone, PartialEq)]
pub struct Options<'a> {
    pub outils: Option<&'a [Value]>,
    /// Le budget de réflexion : `None` libre, 0 coupée, N jetons au plus.
    pub budget: Option<u32>,
    pub temperature: f64,
    pub plafond: u32,
    /// Le modèle doit appeler cet outil (c'est ainsi qu'on obtient une réponse aux valeurs fermées).
    pub outil_impose: Option<&'a str>,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Self {
            outils: None,
            budget: None,
            temperature: 0.6,
            plafond: PLAFOND_JETONS,
            outil_impose: None,
        }
    }
}

/// Le corps d'une requête de chat, avec le budget de réflexion voulu.
pub fn requete(messages: &[Value], options: &Options<'_>) -> Value {
    let mut corps = json!({
        "messages": messages,
        "temperature": options.temperature,
        "max_tokens": options.plafond,
    });
    if let Some(outils) = options.outils.filter(|o| !o.is_empty()) {
        corps["tools"] = Value::Array(outils.to_vec());
        if let Some(nom) = options.outil_impose {
            corps["tool_choice"] = json!({"type": "function", "function": {"name": nom}});
        }
    }
    match options.budget {
        Some(0) => corps["chat_template_kwargs"] = json!({"enable_thinking": false}),
        Some(budget) => corps["thinking_budget_tokens"] = json!(budget),
        None => {}
    }
    corps
}

/// Ce que l'appli fait de chaque serveur, sitôt lancé.
static A_CHAQUE_SERVEUR: OnceLock<fn(&Child)> = OnceLock::new();

/// Donne à l'appli chaque serveur que le jeu lance : elle l'attache à sa propre vie, car [`Serveur`] n'est pas lâché
/// quand le processus du jeu finit d'un coup (fenêtre fermée en pleine partie, plantage). Le moteur, lui, n'appelle
/// pas Windows. À dire une fois, au lancement ; un second appel ne change rien.
pub fn a_chaque_serveur(faire: fn(&Child)) {
    let _ = A_CHAQUE_SERVEUR.set(faire);
}

/// Un serveur llama lancé par le jeu, arrêté quand il est lâché.
#[derive(Debug)]
pub struct Serveur {
    pub modele: Modele,
    pub reglages: Reglages,
    pub moteur: PathBuf,
    pub port: u16,
    /// Où écrire la sortie du serveur (rien si `None`).
    pub journal: Option<PathBuf>,
    processus: Option<Child>,
}

// Le jeu ne parle qu'en HTTP clair au serveur llama de ce PC (`127.0.0.1`) : ni TLS ni certificats, `ureq` est pris
// sans ses fonctions TLS (`moteur/Cargo.toml`). La règle du modèle vise les clients HTTPS, que le socle fournit
// (`aria_coeur::http`) ; le moteur, lui, ne dépend volontairement pas du socle.
#[allow(
    clippy::disallowed_methods,
    reason = "client HTTP local sans TLS : la règle du modèle ne vise que les clients HTTPS"
)]
fn agent(delai: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(delai))
        .build()
        .into()
}

impl Serveur {
    pub fn new(modele: Modele, reglages: Reglages, moteur: &Path, journal: Option<PathBuf>) -> Self {
        Self {
            modele,
            reglages,
            moteur: moteur.to_path_buf(),
            port: PORT,
            journal,
            processus: None,
        }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Lance le serveur et attend qu'il soit prêt ; `Ok(false)` s'il s'arrête ou met trop longtemps.
    pub fn demarrer(&mut self) -> Result<bool, ErreurLLM> {
        if !self.moteur.is_file() {
            return Err(ErreurLLM::MoteurIntrouvable(self.moteur.display().to_string()));
        }
        let mut commande = Command::new(&self.moteur);
        commande.args(arguments_serveur(&self.modele, &self.reglages, self.port));
        match &self.journal {
            Some(chemin) => {
                let fichier = File::create(chemin).map_err(|e| ErreurLLM::Lancement(e.to_string()))?;
                let erreurs = fichier
                    .try_clone()
                    .map_err(|e| ErreurLLM::Lancement(e.to_string()))?;
                commande.stdout(fichier).stderr(erreurs);
            }
            None => {
                commande.stdout(Stdio::null()).stderr(Stdio::null());
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            commande.creation_flags(CREATE_NO_WINDOW);
        }
        let processus = commande
            .spawn()
            .map_err(|e| ErreurLLM::Lancement(e.to_string()))?;
        if let Some(faire) = A_CHAQUE_SERVEUR.get() {
            faire(&processus);
        }
        self.processus = Some(processus);
        let limite = Instant::now() + Duration::from_secs(DELAI_CHARGEMENT);
        let sante = format!("{}/health", self.url());
        let client = agent(Duration::from_secs(2));
        while Instant::now() < limite {
            let arrete = self
                .processus
                .as_mut()
                .is_none_or(|p| p.try_wait().map(|fin| fin.is_some()).unwrap_or(true));
            if arrete {
                self.processus = None;
                return Ok(false);
            }
            // 503 pendant le chargement, ou pas encore à l'écoute : on attend.
            if client.get(&sante).call().is_ok_and(|r| r.status() == 200) {
                return Ok(true);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        self.arreter();
        Ok(false)
    }

    /// Arrête le serveur s'il tourne.
    pub fn arreter(&mut self) {
        if let Some(mut processus) = self.processus.take() {
            // Déjà arrêté, ou plus de processus à tuer : rien à faire de plus.
            let _ = processus.kill();
            let _ = processus.wait();
        }
    }

    /// Vrai si le serveur a été lancé et tourne encore.
    pub fn tourne(&mut self) -> bool {
        self.processus
            .as_mut()
            .is_some_and(|p| matches!(p.try_wait(), Ok(None)))
    }

    /// Envoie la conversation ; renvoie la réponse complète de llama-server (message, usage, timings). `delai` : les
    /// secondes qu'on attend la réponse avant d'y renoncer.
    pub fn discuter(
        &self,
        messages: &[Value],
        options: &Options<'_>,
        delai: u64,
    ) -> Result<Value, ErreurLLM> {
        let corps = requete(messages, options).to_string();
        let mut reponse = agent(Duration::from_secs(delai))
            .post(&format!("{}/v1/chat/completions", self.url()))
            .header("Content-Type", "application/json")
            .send(corps.as_bytes())
            .map_err(|e| ErreurLLM::PasDeReponse(e.to_string()))?;
        let texte = reponse
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| ErreurLLM::PasDeReponse(e.to_string()))?;
        serde_json::from_str(&texte).map_err(|e| ErreurLLM::PasDeReponse(e.to_string()))
    }
}

impl Drop for Serveur {
    fn drop(&mut self) {
        self.arreter();
    }
}

/// Ce qui répond au MJ : le serveur llama, ou un serveur scripté dans les tests (`discuter` de la 0.3).
pub trait Discuter {
    /// Envoie la conversation ; rend la réponse complète, au format OpenAI. `delai` : en secondes.
    fn discuter(&self, messages: &[Value], options: &Options<'_>, delai: u64) -> Result<Value, ErreurLLM>;
}

impl Discuter for Serveur {
    fn discuter(&self, messages: &[Value], options: &Options<'_>, delai: u64) -> Result<Value, ErreurLLM> {
        Serveur::discuter(self, messages, options, delai)
    }
}

/// Un serveur qu'on peut relancer quand il s'est arrêté.
pub trait Relancer: Discuter {
    /// Vrai si le serveur ne tourne plus.
    fn est_arrete(&mut self) -> bool;
    /// Le relance avec les mêmes réglages et attend qu'il soit prêt ; `Ok(false)` s'il ne démarre pas.
    fn relancer(&mut self) -> Result<bool, ErreurLLM>;
}

/// Où en est une relance, pour la dire au joueur et au journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relance {
    Commence,
    Reussie,
    Ratee,
}

impl Relancer for Serveur {
    fn est_arrete(&mut self) -> bool {
        // La connexion se coupe un instant avant que Windows ne dise le processus fini.
        for _ in 0..10 {
            if !self.tourne() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    fn relancer(&mut self) -> Result<bool, ErreurLLM> {
        self.arreter();
        if let Some(journal) = &self.journal {
            // Le nouveau serveur réécrit son journal : l'ancien dit pourquoi il s'est arrêté. Sans lui, on relance
            // quand même.
            let _ = std::fs::rename(journal, journal.with_file_name(JOURNAL_ARRET));
        }
        self.demarrer()
    }
}

/// Le serveur du MJ pendant une partie : s'il s'arrête, il est relancé avec les mêmes réglages et la requête repart,
/// une fois. Le banc, lui, parle au serveur sans ce relais : un modèle qui le fait tomber n'est pas qualifié.
pub struct ServeurRelance<'a, S> {
    serveur: std::cell::RefCell<S>,
    prevenir: Box<dyn Fn(Relance) + 'a>,
}

impl<'a, S: Relancer> ServeurRelance<'a, S> {
    /// `prevenir` reçoit chaque étape d'une relance.
    pub fn new(serveur: S, prevenir: impl Fn(Relance) + 'a) -> Self {
        Self {
            serveur: std::cell::RefCell::new(serveur),
            prevenir: Box::new(prevenir),
        }
    }
}

impl<S: Relancer> Discuter for ServeurRelance<'_, S> {
    fn discuter(&self, messages: &[Value], options: &Options<'_>, delai: u64) -> Result<Value, ErreurLLM> {
        let reponse = self.serveur.borrow().discuter(messages, options, delai);
        if reponse.is_ok() || !self.serveur.borrow_mut().est_arrete() {
            return reponse;
        }
        (self.prevenir)(Relance::Commence);
        let relance = self.serveur.borrow_mut().relancer();
        match relance {
            Ok(true) => {
                (self.prevenir)(Relance::Reussie);
                self.serveur.borrow().discuter(messages, options, delai)
            }
            Ok(false) => {
                (self.prevenir)(Relance::Ratee);
                Err(ErreurLLM::Arrete)
            }
            Err(erreur) => {
                (self.prevenir)(Relance::Ratee);
                Err(erreur)
            }
        }
    }
}

/// Une réplique d'un serveur scripté : une narration, ou des appels d'outils (nom, arguments).
#[derive(Debug, Clone, PartialEq)]
pub enum Replique {
    Texte(String),
    Appels(Vec<(String, Value)>),
    /// Une narration écrite après une réflexion coupée par son budget : le serveur a glissé
    /// [`MESSAGE_FIN_REFLEXION`] au bout de la réflexion.
    ApresCoupure(String),
}

/// Une requête reçue par un serveur scripté : les messages, et les outils s'il y en avait.
pub type Requete = (Vec<Value>, Option<Vec<Value>>);

/// Un serveur qui répond les répliques de son script, dans l'ordre (`ServeurScripte` des tests de la 0.3), puis
/// « Que fais-tu ? ». Il garde ce qu'il a reçu : (messages, outils) de chaque requête, et son budget de réflexion.
/// Les jetons du prompt qu'il annonce peuvent changer en cours de partie (la table les lit pour oublier les vieux
/// échanges), et son script être remplacé.
#[derive(Debug, Default)]
pub struct ServeurScripte {
    script: std::cell::RefCell<std::collections::VecDeque<Replique>>,
    pub recus: std::cell::RefCell<Vec<Requete>>,
    pub budgets: std::cell::RefCell<Vec<Option<u32>>>,
    pub prompt_tokens: std::cell::Cell<u64>,
}

impl ServeurScripte {
    pub fn new(script: Vec<Replique>) -> Self {
        Self {
            script: std::cell::RefCell::new(script.into()),
            recus: std::cell::RefCell::new(Vec::new()),
            budgets: std::cell::RefCell::new(Vec::new()),
            prompt_tokens: std::cell::Cell::new(1000),
        }
    }

    /// Remplace ce qui reste du script (`serveur.script = [...]` des tests de la 0.3).
    pub fn rejouer(&self, script: Vec<Replique>) {
        *self.script.borrow_mut() = script.into();
    }
}

impl Discuter for ServeurScripte {
    fn discuter(&self, messages: &[Value], options: &Options<'_>, _delai: u64) -> Result<Value, ErreurLLM> {
        self.recus
            .borrow_mut()
            .push((messages.to_vec(), options.outils.map(<[Value]>::to_vec)));
        self.budgets.borrow_mut().push(options.budget);
        let suivante = self
            .script
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| Replique::Texte("Que fais-tu ?".to_string()));
        let message = match suivante {
            Replique::Texte(texte) => {
                json!({"role": "assistant", "content": texte, "reasoning_content": "hmm"})
            }
            Replique::ApresCoupure(texte) => json!({
                "role": "assistant",
                "content": texte,
                "reasoning_content": format!("Je cherche dans ma mémoire…\n{MESSAGE_FIN_REFLEXION}\n"),
            }),
            Replique::Appels(appels) => {
                let appels: Vec<Value> = appels
                    .into_iter()
                    .enumerate()
                    .map(|(i, (nom, arguments))| {
                        json!({"id": i.to_string(), "type": "function",
                               "function": {"name": nom, "arguments": arguments.to_string()}})
                    })
                    .collect();
                json!({"role": "assistant", "content": null, "tool_calls": appels})
            }
        };
        Ok(json!({"choices": [{"message": message}],
                  "usage": {"completion_tokens": 5, "prompt_tokens": self.prompt_tokens.get()}}))
    }
}

/// Essai réel : le premier palier qui démarre et laisse assez de VRAM libre ; `None` si aucun.
pub fn demarrer_au_mieux(
    modele: &Modele,
    paliers: &[Reglages],
    moteur: &Path,
    journal: Option<PathBuf>,
) -> Result<Option<Serveur>, ErreurLLM> {
    for reglages in paliers {
        let mut serveur = Serveur::new(modele.clone(), reglages.clone(), moteur, journal.clone());
        if serveur.demarrer()? {
            let libre = materiel::scanner().vram_libre();
            if libre.is_none_or(|l| l >= MARGE) {
                return Ok(Some(serveur));
            }
            serveur.arreter();
        }
        // Le temps que la VRAM soit rendue.
        std::thread::sleep(Duration::from_secs(2));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn messages() -> Vec<Value> {
        vec![json!({"role": "user", "content": "Bonjour"})]
    }

    #[test]
    fn le_serveur_scripte_rejoue_son_script() {
        let s = ServeurScripte::new(vec![
            Replique::Appels(vec![(
                "test_competence".into(),
                json!({"competence": "Piratage"}),
            )]),
            Replique::Texte("La serrure cède.".into()),
        ]);
        let r = s.discuter(&messages(), &Options::default(), 1).unwrap();
        let appel = &r["choices"][0]["message"]["tool_calls"][0]["function"];
        assert_eq!(appel["name"], "test_competence");
        assert_eq!(appel["arguments"], r#"{"competence":"Piratage"}"#);
        let r = s.discuter(&messages(), &Options::default(), 1).unwrap();
        assert_eq!(r["choices"][0]["message"]["content"], "La serrure cède.");
        let r = s.discuter(&messages(), &Options::default(), 1).unwrap();
        assert_eq!(r["choices"][0]["message"]["content"], "Que fais-tu ?");
        assert_eq!(s.recus.borrow().len(), 3);
    }

    /// Un serveur qui tombe à la première requête, et à chaque suivante tant que `pannes` n'est pas épuisé.
    struct Fragile {
        pannes: std::cell::Cell<u32>,
        arrete: std::cell::Cell<bool>,
        redemarre: bool,
        /// Les requêtes reçues, puis les relances.
        requetes: std::rc::Rc<std::cell::Cell<u32>>,
        relances: std::rc::Rc<std::cell::Cell<u32>>,
        /// Il répond une erreur sans s'arrêter.
        tient: bool,
    }

    impl Fragile {
        fn new(pannes: u32, redemarre: bool, tient: bool) -> Self {
            Self {
                pannes: pannes.into(),
                arrete: false.into(),
                redemarre,
                requetes: Default::default(),
                relances: Default::default(),
                tient,
            }
        }
    }

    impl Discuter for Fragile {
        fn discuter(&self, _: &[Value], _: &Options<'_>, _: u64) -> Result<Value, ErreurLLM> {
            self.requetes.set(self.requetes.get() + 1);
            if self.arrete.get() || self.pannes.get() > 0 {
                self.pannes.set(self.pannes.get().saturating_sub(1));
                self.arrete.set(!self.tient);
                return Err(ErreurLLM::PasDeReponse("connexion fermée".into()));
            }
            Ok(json!({"choices": []}))
        }
    }

    impl Relancer for Fragile {
        fn est_arrete(&mut self) -> bool {
            self.arrete.get()
        }

        fn relancer(&mut self) -> Result<bool, ErreurLLM> {
            self.relances.set(self.relances.get() + 1);
            self.arrete.set(!self.redemarre);
            Ok(self.redemarre)
        }
    }

    /// Une requête à ce serveur : la réponse, les requêtes reçues, les relances, et ce que le joueur en apprend.
    fn demander(fragile: Fragile) -> (Result<Value, ErreurLLM>, u32, u32, Vec<Relance>) {
        let (requetes, relances) = (fragile.requetes.clone(), fragile.relances.clone());
        let dit = std::cell::RefCell::new(Vec::new());
        let serveur = ServeurRelance::new(fragile, |etape| dit.borrow_mut().push(etape));
        let reponse = serveur.discuter(&messages(), &Options::default(), 1);
        drop(serveur);
        (reponse, requetes.get(), relances.get(), dit.into_inner())
    }

    #[test]
    fn un_serveur_arrete_est_relance_et_la_requete_repart() {
        let (reponse, requetes, relances, dit) = demander(Fragile::new(1, true, false));
        assert!(reponse.is_ok(), "{reponse:?}");
        assert_eq!((requetes, relances), (2, 1));
        assert_eq!(dit, [Relance::Commence, Relance::Reussie]);
    }

    #[test]
    fn une_seule_relance_par_requete() {
        // Une requête qui fait tomber le serveur à chaque fois ne tourne pas en boucle.
        let (reponse, requetes, relances, _) = demander(Fragile::new(9, true, false));
        assert!(reponse.is_err());
        assert_eq!((requetes, relances), (2, 1));
    }

    #[test]
    fn un_serveur_qui_ne_redemarre_pas_le_dit() {
        let (reponse, requetes, relances, dit) = demander(Fragile::new(1, false, false));
        assert!(matches!(reponse, Err(ErreurLLM::Arrete)), "{reponse:?}");
        assert_eq!((requetes, relances), (1, 1));
        assert_eq!(dit, [Relance::Commence, Relance::Ratee]);
    }

    #[test]
    fn un_serveur_qui_tourne_encore_n_est_pas_relance() {
        let (reponse, requetes, relances, dit) = demander(Fragile::new(1, true, true));
        assert!(matches!(reponse, Err(ErreurLLM::PasDeReponse(_))), "{reponse:?}");
        assert_eq!((requetes, relances), (1, 0));
        assert!(dit.is_empty());
    }

    #[test]
    fn ligne_de_commande() {
        let modele = Modele {
            nom: "Bonsai".into(),
            chemin: PathBuf::from("m.gguf"),
            taille: 0,
            valeurs_kv: 1,
            a_mtp: false,
            contexte_max: 262_144,
            valeurs_fenetre: 0,
            fenetre: 0,
        };
        let args = arguments_serveur(&modele, &Reglages::new(16384), 9000);
        assert_eq!(&args[..2], ["-m", "m.gguf"]);
        assert!(args.iter().any(|a| a == "--jinja"));
        let i = args
            .iter()
            .position(|a| a == "--reasoning-budget-message")
            .unwrap();
        assert_eq!(args[i + 1], MESSAGE_FIN_REFLEXION);
        assert_eq!(&args[args.len() - 2..], ["--port", "9000"]);
    }

    #[test]
    fn budget_de_reflexion() {
        let libre = requete(&messages(), &Options::default());
        assert!(libre.get("thinking_budget_tokens").is_none() && libre.get("chat_template_kwargs").is_none());
        let coupe = requete(
            &messages(),
            &Options {
                budget: Some(0),
                ..Options::default()
            },
        );
        assert_eq!(coupe["chat_template_kwargs"], json!({"enable_thinking": false}));
        let borne = requete(
            &messages(),
            &Options {
                budget: Some(256),
                ..Options::default()
            },
        );
        assert_eq!(borne["thinking_budget_tokens"], 256);
    }

    #[test]
    fn toujours_un_plafond_de_jetons() {
        let outils = [json!({"type": "function"})];
        let corps = requete(
            &messages(),
            &Options {
                outils: Some(&outils),
                outil_impose: Some("plan_du_round"),
                ..Options::default()
            },
        );
        assert_eq!(corps["max_tokens"], PLAFOND_JETONS);
        assert_eq!(corps["tools"], json!([{"type": "function"}]));
        assert_eq!(corps["tool_choice"]["function"]["name"], "plan_du_round");
        assert!(requete(&messages(), &Options::default()).get("tools").is_none());
    }
}
